use super::allowed;

#[test]
fn limits_subscriptions_requests_to_client_actions() {
    assert!(allowed("preview"));
    assert!(allowed("anibt"));
    assert!(allowed("torrent"));
    assert!(!allowed("cutover"));
    assert!(!allowed("../state"));
}
