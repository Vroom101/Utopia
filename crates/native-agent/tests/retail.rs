use native_agent::RetailContext;
use serde_json::{Value, json};

#[test]
fn retail_native_opens_standing_listing_once_and_waits_without_attempts() {
    let init: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/init-p20-byte-bound.json"
    )).unwrap();
    let host: Value = serde_json::from_str(include_str!(
        "../../../fixtures/golden/retail/observation-p20-projection.json"
    )).unwrap();
    let ctx = RetailContext::from_init(&init).unwrap();
    let mut observation = host["observation"].clone();
    observation["cashMgc"] = json!("10000000");
    observation["ownOutlets"] = json!([]);
    let first = ctx.reply_frames("4", &observation);
    let listing = first.iter()
        .find(|frame| frame["intent"]["type"] == "configure_sales")
        .expect("online listing configured once");
    assert_eq!(listing["intent"]["outlet"], json!({"channel":"ONLINE"}));
    assert_ne!(listing["intent"]["stockTargetQty"], "0");
    assert!(first.iter().all(|frame| frame["schemaVersion"] == "0.9"));

    observation["ownOutlets"] = json!([{
        "outlet":{"channel":"ONLINE"},"status":"ACTIVE",
        "askMgc":listing["intent"]["askMgc"], "stockTargetQty":listing["intent"]["stockTargetQty"],
        "stockQty":"0","unmetTargetQty":listing["intent"]["stockTargetQty"],"location":null,
    }]);
    let next = ctx.reply_frames("5", &observation);
    assert!(next.iter().all(|frame| frame["intent"]["type"] != "configure_sales"));
    observation["remainingAttempts"] = json!("0");
    let exhausted = ctx.reply_frames("6", &observation);
    assert_eq!(exhausted.len(), 1);
    assert_eq!(exhausted[0]["type"], "WAIT");
    assert_eq!(exhausted[0]["schemaVersion"], "0.9");
}
