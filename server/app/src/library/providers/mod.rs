use crate::infrastructure::db::{Result, invalid};
pub(crate) use metadata_providers::fields::{valid_id, valid_person};
pub fn provider(s: &str) -> Result<()> {
    if metadata_providers::fields::public_provider(s) {
        Ok(())
    } else {
        Err(invalid("来源无效"))
    }
}

#[cfg(test)]
#[path = "../../../../tests/app/library/providers/tests.rs"]
mod tests;
