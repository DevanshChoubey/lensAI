//! Reading `OpenCost`'s allocation answer (Wave 40). Floats are read from the number's own text
//! into integers here and nowhere else (rule A8).
//!
//! Provenance of the shape. Observed 2026-12-12: opencost.io/docs/integrations/api documents
//! `GET /allocation` with `window` (required: `today`, `7d`, RFC3339 or Unix ranges), `aggregate`
//! (e.g. `namespace`, `controller`, comma-separated lists accepted), `includeIdle` (default
//! false), `step`, `resolution`, `shareIdle`, `idleByNode`, and uses `localhost:9003` as the API
//! URL. The `OpenCost` source `core/pkg/opencost/allocation.go` (read 2026-12-12) tags
//! `name`, `properties`, `window`, `start`, `end`, `cpuCoreRequestAverage`,
//! `cpuCoreUsageAverage`, `cpuCost`, `ramByteRequestAverage`, `ramByteUsageAverage`, `ramCost`, and
//! `pvs` (per-volume).
//!
//! Pending, not confirmed: that `/allocation/compute` (the path the plan names) answers like
//! `/allocation`; the envelope `{"code": 200, "data": [ {name: allocation} ]}` (the docs page does not
//! show it); `pvCost` and `totalCost` as marshalled keys (the struct has no such fields, they are
//! methods); `properties.controller` and `properties.controllerKind`; one set per answer when
//! no `step` is sent. Total cost is not read: the row's total is CPU + memory + storage, so
//! adjustments `OpenCost` folds into `totalCost` are not mixed in. An absent `pvCost` is read as no
//! storage cost (pending); every other figure absent makes the row Unsupported.

use super::cost::{CostAmounts, CostGroup, CostReply, CostRow, CostRowValue, CostUsage};
use super::money::{Cents, scaled_from_json};
use serde::Deserialize;
use serde_json::value::RawValue;
use std::collections::BTreeMap;
use thiserror::Error;

/// Why a body is not an allocation answer.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CostParseError {
    /// Not the JSON of an allocation answer.
    #[error("the answer is not an OpenCost allocation answer: {0}")]
    Shape(String),
    /// `OpenCost` answered with an error code.
    #[error("OpenCost answered code {code}: {message}")]
    Code {
        /// The `code` field.
        code: i64,
        /// The `message` field, when there is one.
        message: String,
    },
    /// More than one allocation set (a stepped answer): not merged, not guessed.
    #[error("the answer holds {0} allocation sets; one was asked for")]
    Sets(usize),
}

#[derive(Deserialize)]
struct Envelope<'a> {
    #[serde(default)]
    code: Option<i64>,
    #[serde(default)]
    message: Option<String>,
    #[serde(borrow, default)]
    data: Option<Vec<BTreeMap<String, Option<Alloc<'a>>>>>,
}

#[derive(Deserialize, Default)]
struct Props {
    #[serde(default)]
    namespace: Option<String>,
    #[serde(default)]
    controller: Option<String>,
    #[serde(default, rename = "controllerKind")]
    controller_kind: Option<String>,
}

#[derive(Deserialize)]
struct Alloc<'a> {
    #[serde(default)]
    properties: Option<Props>,
    #[serde(borrow, default, rename = "cpuCost")]
    cpu_cost: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "ramCost")]
    ram_cost: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "pvCost")]
    pv_cost: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "cpuCoreRequestAverage")]
    cpu_request: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "cpuCoreUsageAverage")]
    cpu_usage: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "ramByteRequestAverage")]
    ram_request: Option<&'a RawValue>,
    #[serde(borrow, default, rename = "ramByteUsageAverage")]
    ram_usage: Option<&'a RawValue>,
}

fn figure(name: &str, raw: Option<&RawValue>, scale: u32, cents: bool) -> Result<u64, String> {
    let token = raw.map_or("null", RawValue::get);
    let read = if cents {
        Cents::from_json_dollars(token).map(Cents::get)
    } else {
        scaled_from_json(token, scale)
    };
    read.map_err(|e| format!("{name}: {e}"))
}

fn value_of(a: &Alloc<'_>) -> Result<CostRowValue, String> {
    let storage = match a.pv_cost {
        None => 0,
        Some(raw) => figure("pvCost", Some(raw), 2, true)?,
    };
    let amounts = CostAmounts {
        cpu: Cents::new(figure("cpuCost", a.cpu_cost, 2, true)?),
        memory: Cents::new(figure("ramCost", a.ram_cost, 2, true)?),
        storage: Cents::new(storage),
    };
    let usage = CostUsage {
        // Cores to millicores: scale 3.
        cpu_requested_millis: figure("cpuCoreRequestAverage", a.cpu_request, 3, false)?,
        cpu_used_millis: figure("cpuCoreUsageAverage", a.cpu_usage, 3, false)?,
        memory_requested_bytes: figure("ramByteRequestAverage", a.ram_request, 0, false)?,
        memory_used_bytes: figure("ramByteUsageAverage", a.ram_usage, 0, false)?,
    };
    if amounts.total().is_none() {
        return Err("the cost is out of range".to_owned());
    }
    Ok(CostRowValue::Known { amounts, usage })
}

fn row_of(name: &str, a: &Alloc<'_>, group: CostGroup) -> CostRow {
    let props = a.properties.as_ref();
    let (display, namespace, kind) = match group {
        CostGroup::Namespace => (
            props
                .and_then(|p| p.namespace.clone())
                .unwrap_or_else(|| name.to_owned()),
            None,
            None,
        ),
        CostGroup::Workload => (
            props
                .and_then(|p| p.controller.clone())
                .or_else(|| name.rsplit('/').next().map(str::to_owned))
                .unwrap_or_else(|| name.to_owned()),
            props.and_then(|p| p.namespace.clone()),
            props.and_then(|p| p.controller_kind.clone()),
        ),
    };
    CostRow {
        name: display,
        namespace,
        kind,
        value: value_of(a).unwrap_or_else(|reason| CostRowValue::Unsupported { reason }),
    }
}

/// Reads an allocation answer into rows. An allocation `__idle__` is not asked for and is skipped
/// if it is there. Rows are sorted as [`CostReply::sort_rows`] does. An allocation set that is
/// empty or `null` is no rows (the caller says "no data yet").
///
/// # Errors
///
/// [`CostParseError`] when the body is not an allocation answer, carries an error code, or holds
/// more than one set.
pub fn parse_allocations(body: &[u8], group: CostGroup) -> Result<Vec<CostRow>, CostParseError> {
    let envelope: Envelope<'_> =
        serde_json::from_slice(body).map_err(|e| CostParseError::Shape(e.to_string()))?;
    if let Some(code) = envelope.code.filter(|c| !(200..300).contains(c)) {
        return Err(CostParseError::Code {
            code,
            message: envelope.message.unwrap_or_default(),
        });
    }
    let sets = envelope.data.unwrap_or_default();
    if sets.len() > 1 {
        return Err(CostParseError::Sets(sets.len()));
    }
    let mut rows: Vec<CostRow> = sets
        .into_iter()
        .flatten()
        .filter(|(name, _)| name != "__idle__")
        .filter_map(|(name, alloc)| alloc.map(|a| row_of(&name, &a, group)))
        .collect();
    CostReply::sort_rows(&mut rows);
    Ok(rows)
}

#[cfg(test)]
mod tests;
