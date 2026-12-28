use crate::infrastructure::db::{Result, invalid};
use chrono::{FixedOffset, Utc};
use std::str::FromStr;
pub(crate) fn next(expression: &str) -> Result<String> {
    if expression.is_empty() {
        return Ok(String::new());
    }
    let fields: Vec<_> = expression.split_whitespace().collect();
    let bad = || invalid("Cron 需要五段，星期使用 MON–SUN 或 *，按北京时间执行");
    if expression.len() > 120
        || fields.len() != 5
        || fields[4].chars().any(|v| v.is_ascii_digit())
        || fields.iter().any(|v| v.contains("/0"))
    {
        return Err(bad());
    }
    let zone = FixedOffset::east_opt(28800).unwrap();
    let now = Utc::now().with_timezone(&zone);
    cron::Schedule::from_str(&format!("0 {expression}"))
        .map_err(|_| bad())?
        .after(&now)
        .next()
        .map(|t| t.to_rfc3339())
        .ok_or_else(bad)
}
