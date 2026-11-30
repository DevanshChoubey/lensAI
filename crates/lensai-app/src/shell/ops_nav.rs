//! The Wave 10 and 11 screens as the shell names them: Delivery (Argo CD, Flux, Argo Rollouts),
//! Scaling (HPA, KEDA, VPA, Karpenter) and Secret sync (External Secrets), as in the mock's `NAV`
//! (`design/mock/index.html`, groups "Config", "Scaling" and "Delivery").

/// One of the operator screens. One variant per sidebar entry; no wildcard reads it (rule A3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum OpsScreen {
    /// Delivery > Delivery home: the three tools and what needs attention.
    DeliveryHome,
    /// Delivery > Argo CD applications.
    ArgoApps,
    /// Delivery > Flux resources.
    Flux,
    /// Delivery > Rollouts.
    Rollouts,
    /// Scaling > Scaling home: the tools, what needs attention, the workloads and their scalers.
    ScalingHome,
    /// Scaling > KEDA scalers.
    Keda,
    /// Scaling > Vertical recommendations.
    Vpa,
    /// Scaling > Karpenter.
    Karpenter,
    /// Config > Secret sync.
    SecretSync,
}

impl OpsScreen {
    /// Whether the screen reads the delivery operators (watches and the presence read).
    pub fn is_delivery(self) -> bool {
        match self {
            Self::DeliveryHome | Self::ArgoApps | Self::Flux | Self::Rollouts => true,
            Self::ScalingHome | Self::Keda | Self::Vpa | Self::Karpenter | Self::SecretSync => {
                false
            }
        }
    }

    /// Whether the screen is drawn from the scaling read (`Api::scaling_inputs`).
    pub fn is_scaling(self) -> bool {
        match self {
            Self::ScalingHome | Self::Keda | Self::Vpa | Self::Karpenter => true,
            Self::DeliveryHome
            | Self::ArgoApps
            | Self::Flux
            | Self::Rollouts
            | Self::SecretSync => false,
        }
    }
}
