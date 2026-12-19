use rust_decimal::Decimal;
use thiserror::Error;

/// Canonical error variants returned by the pure domain engine.
#[derive(Debug, Clone, PartialEq, Eq, Error)]
pub enum CoreError {
    #[error("Invalid input: {0}")]
    InvalidInput(String),

    #[error("Division by zero: {0}")]
    DivisionByZero(String),

    #[error("Negative value is not allowed for '{field}'")]
    NegativeValueNotAllowed { field: &'static str },

    #[error(
        "Nested sub-recipe forbidden: '{parent_recipe}' cannot reference sub-recipe '{sub_recipe}'"
    )]
    NestedSubRecipeForbidden {
        parent_recipe: String,
        sub_recipe: String,
    },

    #[error(
        "Insufficient stock for item '{item_id}': required={required}, available={available}, shortage={shortage}"
    )]
    InsufficientStock {
        item_id: String,
        required: Decimal,
        available: Decimal,
        shortage: Decimal,
    },

    #[error("Illegal {entity} transition from '{from}' to '{to}'")]
    InvalidStateTransition {
        entity: &'static str,
        from: String,
        to: String,
    },
}
