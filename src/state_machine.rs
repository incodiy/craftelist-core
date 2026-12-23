use serde::{Deserialize, Serialize};

use crate::CoreError;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum OrderStatus {
    Draft,
    AwaitingPayment,
    AwaitingVerification,
    Confirmed,
    InProduction,
    Ready,
    Completed,
    Voided,
    Refunded,
    Expired,
}

#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize)]
pub struct OrderTransitionContext {
    /// Required for `Completed -> Voided` (`ADR-017` same accounting period or open shift).
    pub is_same_accounting_period_or_open_shift: bool,
    /// Required for `Completed -> Voided` (`ADR-017`: only `INPUT_ERROR_UNHANDLED` allowed).
    pub is_input_error_unhandled: bool,
    /// Marks damaged food return (never restored to sellable stock per `SP-09`).
    pub has_damaged_food_return: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum ProductionBatchStatus {
    Planned,
    InProgress,
    Completed,
    Cancelled,
}

/// Validate explicit Order state transitions (`ADR-017`, Invariant #12).
pub fn validate_order_transition(
    from: OrderStatus,
    to: OrderStatus,
    ctx: OrderTransitionContext,
) -> Result<(), CoreError> {
    use OrderStatus::{
        AwaitingPayment, AwaitingVerification, Completed, Confirmed, Draft, Expired, InProduction,
        Ready, Refunded, Voided,
    };

    let allowed = match (from, to) {
        (Draft, AwaitingPayment | Confirmed | Completed | Voided) => true,
        (AwaitingPayment, AwaitingVerification | Confirmed | Expired | Voided) => true,
        (AwaitingVerification, Confirmed | AwaitingPayment | Voided) => true,
        (Confirmed, InProduction | Ready | Completed | Voided | Refunded) => true,
        (InProduction, Ready | Voided) => true,
        (Ready, Completed | Voided | Refunded) => true,
        (Completed, Voided) => {
            ctx.is_same_accounting_period_or_open_shift
                && ctx.is_input_error_unhandled
                && !ctx.has_damaged_food_return
        }
        (Completed, Refunded) => true,
        _ => false,
    };

    if allowed {
        return Ok(());
    }

    Err(CoreError::InvalidStateTransition {
        entity: "order",
        from: format!("{from:?}"),
        to: format!("{to:?}"),
    })
}

/// Validate explicit Production Batch state transitions (Invariant #12).
pub fn validate_production_transition(
    from: ProductionBatchStatus,
    to: ProductionBatchStatus,
) -> Result<(), CoreError> {
    use ProductionBatchStatus::{Cancelled, Completed, InProgress, Planned};

    let allowed = matches!(
        (from, to),
        (Planned, InProgress | Cancelled) | (InProgress, Completed | Cancelled)
    );

    if allowed {
        return Ok(());
    }

    Err(CoreError::InvalidStateTransition {
        entity: "production_batch",
        from: format!("{from:?}"),
        to: format!("{to:?}"),
    })
}
