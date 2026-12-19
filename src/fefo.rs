use chrono::{DateTime, NaiveDate, Utc};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use uuid::Uuid;

use crate::money::{ensure_non_negative, ensure_positive, round_scale4};
use crate::CoreError;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InventoryLotInput {
    pub lot_id: Uuid,
    pub item_id: String,
    pub qty_remaining: Decimal,
    pub remaining_value: Decimal,
    pub expiry_date: Option<NaiveDate>,
    pub received_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FefoAllocationLine {
    pub lot_id: Uuid,
    pub allocated_qty: Decimal,
    pub allocated_cost: Decimal,
    pub qty_remaining_after: Decimal,
    pub remaining_value_after: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FefoAllocationResult {
    pub item_id: String,
    pub allocations: Vec<FefoAllocationLine>,
    pub total_allocated_qty: Decimal,
    pub total_allocated_cost: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ActualBatchCosting {
    pub unit_cogs: Option<Decimal>,
    pub waste_spoilage_expense: Decimal,
}

/// Allocate inventory using strict FEFO order with residual rounding absorption (`0g == Rp 0`, `ADR-015`).
pub fn allocate_fefo(
    item_id: &str,
    required_qty: Decimal,
    reference_date: NaiveDate,
    lots: &[InventoryLotInput],
) -> Result<FefoAllocationResult, CoreError> {
    ensure_positive(required_qty, "required_qty")?;

    let mut eligible: Vec<&InventoryLotInput> = lots
        .iter()
        .filter(|lot| {
            lot.item_id == item_id
                && lot.qty_remaining > Decimal::ZERO
                && lot.expiry_date.is_none_or(|d| d >= reference_date)
        })
        .collect();

    eligible.sort_by_key(|lot| {
        (
            lot.expiry_date.is_none(),
            lot.expiry_date,
            lot.received_at,
            lot.lot_id,
        )
    });

    let available: Decimal = eligible.iter().map(|lot| lot.qty_remaining).sum();
    if available < required_qty {
        return Err(CoreError::InsufficientStock {
            item_id: item_id.to_owned(),
            required: round_scale4(required_qty),
            available: round_scale4(available),
            shortage: round_scale4(required_qty - available),
        });
    }

    let mut remaining_needed = required_qty;
    let mut allocations = Vec::new();
    let mut total_cost = Decimal::ZERO;

    for lot in eligible {
        if remaining_needed.is_zero() {
            break;
        }
        ensure_non_negative(lot.remaining_value, "lot.remaining_value")?;
        let take_qty = remaining_needed.min(lot.qty_remaining);
        let (alloc_cost, rem_val_after) = if take_qty == lot.qty_remaining {
            // ADR-015: Absorb residual rounding so an exhausted lot always equals exactly Rp 0.
            (lot.remaining_value, Decimal::ZERO)
        } else {
            let proportional = round_scale4((lot.remaining_value * take_qty) / lot.qty_remaining);
            let clamped = proportional.min(lot.remaining_value);
            (clamped, lot.remaining_value - clamped)
        };

        allocations.push(FefoAllocationLine {
            lot_id: lot.lot_id,
            allocated_qty: round_scale4(take_qty),
            allocated_cost: round_scale4(alloc_cost),
            qty_remaining_after: round_scale4(lot.qty_remaining - take_qty),
            remaining_value_after: round_scale4(rem_val_after),
        });
        total_cost += alloc_cost;
        remaining_needed -= take_qty;
    }

    Ok(FefoAllocationResult {
        item_id: item_id.to_owned(),
        allocations,
        total_allocated_qty: round_scale4(required_qty),
        total_allocated_cost: round_scale4(total_cost),
    })
}

/// Compute actual batch unit COGS or single-source waste expense when `actual_yield_qty == 0` (`ADR-017`).
pub fn compute_actual_unit_cogs(
    total_consumed_cost: Decimal,
    actual_yield_qty: Decimal,
) -> Result<ActualBatchCosting, CoreError> {
    ensure_non_negative(total_consumed_cost, "total_consumed_cost")?;
    ensure_non_negative(actual_yield_qty, "actual_yield_qty")?;

    if actual_yield_qty.is_zero() {
        return Ok(ActualBatchCosting {
            unit_cogs: None,
            waste_spoilage_expense: round_scale4(total_consumed_cost),
        });
    }

    Ok(ActualBatchCosting {
        unit_cogs: Some(round_scale4(total_consumed_cost / actual_yield_qty)),
        waste_spoilage_expense: Decimal::ZERO,
    })
}
