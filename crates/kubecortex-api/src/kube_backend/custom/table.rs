//! The server's Table representation of a list (`Accept: application/json;as=Table;v=v1;
//! g=meta.k8s.io`) as a [`CustomList`] (rules A1, A8). The server evaluates the CRD's printer
//! columns; no `JSONPath` is evaluated here.
//!
//! Cells: a string is text; an integer is an exact number; a `date` is a time when the server
//! sent a timestamp, and for the `Age` column the object's `creationTimestamp` (the server
//! prints that column as a relative age such as `5d`, which is not a time); anything that cannot
//! be shown exactly is `Unknown` with the reason, never a guess.

use crate::kube_backend::convert::parse_time;
use kubecortex_core::{Cell, CustomList, KindRow};
use kubecortex_kube::k8s_openapi::serde_json::{self, Number, Value};
use std::time::SystemTime;

/// Why a body is not a usable Table.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum TableProblem {
    /// The server did not answer with a Table (it ignored the Accept header, or it is not JSON):
    /// the caller falls back to names and ages.
    NotATable(String),
    /// It is a Table but a row cannot be used; the list is reported as failed.
    Broken(String),
}

struct Column {
    name: String,
    type_: String,
    /// Index in the server's `cells`.
    index: usize,
}

fn text_field<'a>(value: &'a Value, key: &str) -> Option<&'a str> {
    value.get(key).and_then(Value::as_str)
}

/// The columns to show: those with priority 0 (`kubectl get`'s default view), other than the
/// first `Name` column, which every list starts with.
fn visible_columns(table: &Value) -> Result<Vec<Column>, TableProblem> {
    let defs = table
        .get("columnDefinitions")
        .and_then(Value::as_array)
        .ok_or_else(|| TableProblem::NotATable("the Table has no columnDefinitions".to_owned()))?;
    let mut columns = Vec::new();
    let mut seen_name = false;
    for (index, def) in defs.iter().enumerate() {
        let name = text_field(def, "name")
            .ok_or_else(|| TableProblem::Broken(format!("column {index} has no name")))?;
        if name == "Name" && !seen_name {
            seen_name = true;
            continue;
        }
        if def.get("priority").and_then(Value::as_i64).unwrap_or(0) != 0 {
            continue;
        }
        columns.push(Column {
            name: name.to_owned(),
            type_: text_field(def, "type").unwrap_or_default().to_owned(),
            index,
        });
    }
    Ok(columns)
}

fn whole_number(n: &Number) -> Option<Cell> {
    n.as_u64()
        .map(Cell::Number)
        .or_else(|| n.as_i64().map(|i| Cell::Text(i.to_string())))
}

/// One cell of a row, by its column.
fn cell(column: &Column, value: Option<&Value>, created: Option<SystemTime>) -> Cell {
    let unknown = |why: &str| Cell::Unknown {
        reason: why.to_owned(),
    };
    let Some(value) = value.filter(|v| !v.is_null()) else {
        return Cell::None;
    };
    match (column.type_.as_str(), value) {
        ("string", Value::String(s)) => {
            if s.is_empty() {
                Cell::None
            } else {
                Cell::Text(s.clone())
            }
        }
        ("integer", Value::Number(n)) => {
            whole_number(n).unwrap_or_else(|| unknown("the server sent a non-integer figure"))
        }
        ("number", Value::Number(n)) => {
            whole_number(n).unwrap_or_else(|| unknown("decimal figures are not rendered exactly"))
        }
        ("boolean", Value::Bool(b)) => Cell::Text(b.to_string()),
        ("date", Value::String(s)) => match parse_time(s) {
            Some(at) => Cell::Time(at),
            None if column.name == "Age" => {
                created.map_or_else(|| unknown("no creation time"), Cell::Time)
            }
            None => unknown("the server printed a relative age, not a timestamp"),
        },
        (kind @ ("string" | "integer" | "number" | "boolean" | "date"), _) => {
            unknown(&format!("a {kind} column held a value of another type"))
        }
        (other, _) => unknown(&format!("column type {other:?} is not rendered")),
    }
}

fn row_of(
    row: &Value,
    columns: &[Column],
    namespaced: bool,
    position: usize,
) -> Result<KindRow, TableProblem> {
    let meta = row
        .get("object")
        .and_then(|o| o.get("metadata"))
        .ok_or_else(|| TableProblem::Broken(format!("row {position} has no object metadata")))?;
    let name = text_field(meta, "name")
        .ok_or_else(|| TableProblem::Broken(format!("row {position} has no name")))?;
    let namespace = namespaced
        .then(|| text_field(meta, "namespace").map(str::to_owned))
        .flatten();
    let created = match text_field(meta, "creationTimestamp") {
        None => None,
        Some(text) => Some(parse_time(text).ok_or_else(|| {
            TableProblem::Broken(format!(
                "row {name}: creation time {text:?} is not RFC 3339"
            ))
        })?),
    };
    let cells = row
        .get("cells")
        .and_then(Value::as_array)
        .ok_or_else(|| TableProblem::Broken(format!("row {name} has no cells")))?;
    let mut out = vec![Cell::Text(name.to_owned())];
    if namespaced {
        out.push(namespace.clone().map_or(Cell::None, Cell::Text));
    }
    out.extend(columns.iter().map(|c| cell(c, cells.get(c.index), created)));
    Ok(KindRow {
        kind: None,
        name: name.to_owned(),
        namespace,
        created,
        cells: out,
    })
}

/// Turns a Table body into the list: `Name`, `Namespace` for a namespaced kind, then the
/// server's priority-0 columns; rows sorted by (namespace, name) (rule A7).
pub(super) fn parse_table(body: &str, namespaced: bool) -> Result<CustomList, TableProblem> {
    let table: Value = serde_json::from_str(body)
        .map_err(|_| TableProblem::NotATable("the answer is not JSON".to_owned()))?;
    match text_field(&table, "kind") {
        Some("Table") => {}
        Some(other) => {
            return Err(TableProblem::NotATable(format!(
                "the server answered a {other}, not a Table"
            )));
        }
        None => return Err(TableProblem::NotATable("the answer has no kind".to_owned())),
    }
    let columns = visible_columns(&table)?;
    let rows = table
        .get("rows")
        .and_then(Value::as_array)
        .ok_or_else(|| TableProblem::Broken("the Table has no rows list".to_owned()))?;
    let mut out = rows
        .iter()
        .enumerate()
        .map(|(i, row)| row_of(row, &columns, namespaced, i))
        .collect::<Result<Vec<_>, _>>()?;
    out.sort_by(|a, b| (&a.namespace, &a.name).cmp(&(&b.namespace, &b.name)));
    let mut headings = vec!["Name".to_owned()];
    if namespaced {
        headings.push("Namespace".to_owned());
    }
    headings.extend(columns.into_iter().map(|c| c.name));
    Ok(CustomList {
        columns: headings,
        rows: out,
    })
}
