use crate::library::cron::next;

#[test]
fn schedules() {
    assert!(next("30 8 * * MON-FRI").unwrap().ends_with("+08:00"));
    assert!(next("*/15 * * * *").is_ok());
    for invalid in ["a b c d e", "0 25 * * *", "* * * * 0", "*/0 * * * *"] {
        assert!(next(invalid).is_err());
    }
    assert_eq!(next("").unwrap(), "");
}
