use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::Router;
use axum::routing::{get, post};
use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use reqwest::Client;
use serde_json::{Value, json};
use taskrx_core::domain::{
    InstanceStatus, NoticeResolution, Plan, PlanStep, PlanStepAction, PlanStepOffset, Priority,
    ReminderKind, ScheduleTimes, SourceKind, SpacingRule, TimezonePolicy, default_profile_id,
    instance_id_for,
};
use taskrx_core::events::{DomainEvent, EventStore, MasterKey};
use taskrx_core::events::store::AnswerOccurrenceInput;
use tokio::net::TcpListener;

use taskrx_relay::db::RelayDb;
use taskrx_relay::mailbox::poll_once;
use taskrx_relay::{AppState, RelayConfig, build_router};

struct TestServer {
    base_url: String,
    state: AppState,
    client: Client,
}

async fn spawn_relay(config: RelayConfig) -> TestServer {
    let db = RelayDb::open_in_memory().expect("in-memory sqlite db");
    let state = AppState::new(db, config).expect("app state");
    let app = build_router(state.clone());
    let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind tcp");
    let addr = listener.local_addr().expect("local addr");
    tokio::spawn(async move {
        axum::serve(listener, app).await.expect("serve relay");
    });

    TestServer {
        base_url: format!("http://{addr}"),
        state,
        client: Client::new(),
    }
}

async fn login_device(
    srv: &TestServer,
    email: &str,
    device_name: Option<&str>,
) -> Value {
    let start_resp = srv
        .client
        .post(format!("{}/v1/auth/start", srv.base_url))
        .json(&json!({ "email": email }))
        .send()
        .await
        .unwrap();
    assert_eq!(start_resp.status(), 200);
    let start_json: Value = start_resp.json().await.unwrap();
    let code = start_json["devCode"]
        .as_str()
        .expect("devCode must be present in dev mode");

    let mut verify_body = json!({
        "email": email,
        "code": code,
    });
    if let Some(name) = device_name {
        verify_body["deviceName"] = json!(name);
    }

    let verify_resp = srv
        .client
        .post(format!("{}/v1/auth/verify", srv.base_url))
        .json(&verify_body)
        .send()
        .await
        .unwrap();
    assert_eq!(verify_resp.status(), 200);
    verify_resp.json().await.unwrap()
}

#[tokio::test]
async fn health_endpoint_returns_ok() {
    let srv = spawn_relay(RelayConfig::default()).await;
    let resp = srv
        .client
        .get(format!("{}/health", srv.base_url))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 200);
    let body: Value = resp.json().await.unwrap();
    assert_eq!(body, json!({ "ok": true }));
}

#[tokio::test]
async fn auth_start_enforces_allowlist_email_validation_and_dev_echo_flag() {
    let srv_echo = spawn_relay(RelayConfig {
        allowed_emails: vec!["rob@example.com".to_string()],
        dev_echo_code: true,
        ..RelayConfig::default()
    })
    .await;

    // Invalid email -> 400
    let bad = srv_echo
        .client
        .post(format!("{}/v1/auth/start", srv_echo.base_url))
        .json(&json!({ "email": "not-an-email" }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);

    // Not in allowlist -> 403
    let denied = srv_echo
        .client
        .post(format!("{}/v1/auth/start", srv_echo.base_url))
        .json(&json!({ "email": "stranger@example.com" }))
        .send()
        .await
        .unwrap();
    assert_eq!(denied.status(), 403);

    // Allowed email (case/whitespace normalized) -> 200 with devCode
    let ok = srv_echo
        .client
        .post(format!("{}/v1/auth/start", srv_echo.base_url))
        .json(&json!({ "email": "  Rob@Example.COM " }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok.status(), 200);
    let body: Value = ok.json().await.unwrap();
    assert_eq!(body["ok"], true);
    assert_eq!(body["expiresInSeconds"], 600);
    let code = body["devCode"].as_str().unwrap();
    assert_eq!(code.len(), 6);
    assert!(code.bytes().all(|b| b.is_ascii_digit()));

    // Without RELAY_DEV_ECHO_CODE=1, devCode MUST NOT be returned
    let srv_prod = spawn_relay(RelayConfig {
        dev_echo_code: false,
        ..RelayConfig::default()
    })
    .await;
    let prod_resp = srv_prod
        .client
        .post(format!("{}/v1/auth/start", srv_prod.base_url))
        .json(&json!({ "email": "rob@example.com" }))
        .send()
        .await
        .unwrap();
    assert_eq!(prod_resp.status(), 200);
    let prod_body: Value = prod_resp.json().await.unwrap();
    assert_eq!(prod_body, json!({ "ok": true, "expiresInSeconds": 600 }));
}

#[tokio::test]
async fn auth_verify_enforces_max_5_attempts_and_supports_multi_device_and_revoke() {
    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        ..RelayConfig::default()
    })
    .await;

    // Unauthenticated requests get 401
    for path in [
        "/v1/auth/me",
        "/v1/events",
        "/v1/stream",
        "/v1/rxnorm/search?q=asp",
        "/v1/rxnorm/rxcui/1191",
    ] {
        let resp = srv
            .client
            .get(format!("{}{path}", srv.base_url))
            .send()
            .await
            .unwrap();
        assert_eq!(resp.status(), 401, "expected 401 on {path}");
    }

    // Start challenge and fail 5 times -> 6th attempt fails with 429 even with the right code
    let start_json: Value = srv
        .client
        .post(format!("{}/v1/auth/start", srv.base_url))
        .json(&json!({ "email": "rob@example.com" }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let real_code = start_json["devCode"].as_str().unwrap().to_string();
    let wrong_code = if real_code == "000000" {
        "111111"
    } else {
        "000000"
    };

    for _ in 0..5 {
        let r = srv
            .client
            .post(format!("{}/v1/auth/verify", srv.base_url))
            .json(&json!({ "email": "rob@example.com", "code": wrong_code }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 401);
    }

    let locked = srv
        .client
        .post(format!("{}/v1/auth/verify", srv.base_url))
        .json(&json!({ "email": "rob@example.com", "code": real_code }))
        .send()
        .await
        .unwrap();
    assert_eq!(locked.status(), 429);

    // Multi-device simultaneous login: desktop + android share userId, keep distinct deviceId & tokens
    let desktop = login_device(&srv, "rob@example.com", Some("desktop")).await;
    let android = login_device(&srv, "rob@example.com", Some("android")).await;
    let phone2 = login_device(&srv, "rob@example.com", None).await;

    let d_token = desktop["token"].as_str().unwrap();
    let a_token = android["token"].as_str().unwrap();
    let p_token = phone2["token"].as_str().unwrap();

    assert!(d_token.starts_with("trx_"));
    assert!(a_token.starts_with("trx_"));
    assert_ne!(d_token, a_token);
    assert_eq!(desktop["userId"], android["userId"]);
    assert_eq!(desktop["userId"], phone2["userId"]);
    assert!(desktop["userId"].as_str().unwrap().starts_with("usr_"));
    assert_ne!(desktop["deviceId"], android["deviceId"]);

    // Both tokens work on /v1/auth/me concurrently
    let me_d: Value = srv
        .client
        .get(format!("{}/v1/auth/me", srv.base_url))
        .bearer_auth(d_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        me_d,
        json!({
            "userId": desktop["userId"],
            "email": "rob@example.com",
            "deviceId": desktop["deviceId"],
            "hasMailboxPubkey": false
        })
    );

    // Self-revoke with empty body revokes ONLY phone2, leaving desktop & android active
    let revoke_self = srv
        .client
        .post(format!("{}/v1/auth/revoke", srv.base_url))
        .bearer_auth(p_token)
        .send()
        .await
        .unwrap();
    assert_eq!(revoke_self.status(), 200);
    assert_eq!(revoke_self.json::<Value>().await.unwrap(), json!({ "ok": true }));

    let p_after = srv
        .client
        .get(format!("{}/v1/auth/me", srv.base_url))
        .bearer_auth(p_token)
        .send()
        .await
        .unwrap();
    assert_eq!(p_after.status(), 401);

    // Targeted deviceId revoke from desktop revokes android
    let revoke_android = srv
        .client
        .post(format!("{}/v1/auth/revoke", srv.base_url))
        .bearer_auth(d_token)
        .json(&json!({ "deviceId": android["deviceId"] }))
        .send()
        .await
        .unwrap();
    assert_eq!(revoke_android.status(), 200);

    let a_after = srv
        .client
        .get(format!("{}/v1/auth/me", srv.base_url))
        .bearer_auth(a_token)
        .send()
        .await
        .unwrap();
    assert_eq!(a_after.status(), 401);

    // Desktop remains active
    let d_still = srv
        .client
        .get(format!("{}/v1/auth/me", srv.base_url))
        .bearer_auth(d_token)
        .send()
        .await
        .unwrap();
    assert_eq!(d_still.status(), 200);
}

#[tokio::test]
async fn auth_start_delivers_via_jmap_email_submission_when_configured() {
    let sent_bodies: Arc<Mutex<Vec<Value>>> = Arc::new(Mutex::new(Vec::new()));
    let sent_bodies_ref = Arc::clone(&sent_bodies);

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let base_url = format!("http://{addr}");
    let api_url = format!("{base_url}/jmap/api/");

    let app = Router::new()
        .route(
            "/jmap/session",
            get({
                let api_url = api_url.clone();
                move || {
                    let api_url = api_url.clone();
                    async move {
                        axum::Json(json!({
                            "apiUrl": api_url,
                            "primaryAccounts": {
                                "urn:ietf:params:jmap:mail": "acct-mail",
                                "urn:ietf:params:jmap:submission": "acct-sub"
                            }
                        }))
                    }
                }
            }),
        )
        .route(
            "/jmap/api/",
            post(move |axum::Json(payload): axum::Json<Value>| {
                let sent_bodies_ref = Arc::clone(&sent_bodies_ref);
                async move {
                    let calls = payload["methodCalls"].as_array().cloned().unwrap_or_default();
                    let first_method = calls
                        .first()
                        .and_then(|c| c.get(0))
                        .and_then(Value::as_str)
                        .unwrap_or("");
                    if first_method == "Mailbox/get" {
                        axum::Json(json!({
                            "methodResponses": [
                                ["Mailbox/get", { "list": [{ "id": "mb-sent", "role": "sent" }] }, "mb"],
                                ["Identity/get", { "list": [{ "id": "id-1", "email": "auth@taskrx.example" }] }, "id"]
                            ]
                        }))
                    } else {
                        sent_bodies_ref.lock().unwrap().push(payload);
                        axum::Json(json!({
                            "methodResponses": [
                                ["Email/set", { "created": { "auth_code": { "id": "em-1" } } }, "e"],
                                ["EmailSubmission/set", { "created": { "send_code": { "id": "sub-1" } } }, "s"]
                            ]
                        }))
                    }
                }
            }),
        );

    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let srv = spawn_relay(RelayConfig {
        auth_jmap_token: Some("jmap-auth-secret".to_string()),
        auth_from_email: Some("auth@taskrx.example".to_string()),
        jmap_session_url: format!("{base_url}/jmap/session"),
        dev_echo_code: false,
        ..RelayConfig::default()
    })
    .await;

    let start = srv
        .client
        .post(format!("{}/v1/auth/start", srv.base_url))
        .json(&json!({ "email": "rob@example.com" }))
        .send()
        .await
        .unwrap();
    assert_eq!(start.status(), 200);
    let start_json: Value = start.json().await.unwrap();
    assert!(start_json.get("devCode").is_none());

    let code = {
        let recorded = sent_bodies.lock().unwrap();
        assert_eq!(recorded.len(), 1);
        let email_create = &recorded[0]["methodCalls"][0][1]["create"]["auth_code"];
        assert_eq!(email_create["from"][0]["email"], "auth@taskrx.example");
        assert_eq!(email_create["to"][0]["email"], "rob@example.com");
        let body_val = email_create["bodyValues"]["body"]["value"].as_str().unwrap();
        body_val
            .split_whitespace()
            .find(|w| w.len() == 6 && w.bytes().all(|b| b.is_ascii_digit()))
            .expect("6-digit code in email body")
            .to_string()
    };

    // Extracted emailed code verifies cleanly
    let verify = srv
        .client
        .post(format!("{}/v1/auth/verify", srv.base_url))
        .json(&json!({ "email": "rob@example.com", "code": code }))
        .send()
        .await
        .unwrap();
    assert_eq!(verify.status(), 200);
}

#[tokio::test]
async fn auth_start_returns_502_on_jmap_failure_and_verify_rejects_expired_challenge() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let app = Router::new().route(
        "/jmap/session",
        get(|| async { axum::http::StatusCode::INTERNAL_SERVER_ERROR }),
    );
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let srv = spawn_relay(RelayConfig {
        auth_jmap_token: Some("bad-secret".to_string()),
        auth_from_email: Some("auth@taskrx.example".to_string()),
        jmap_session_url: format!("http://{addr}/jmap/session"),
        ..RelayConfig::default()
    })
    .await;

    let fail = srv
        .client
        .post(format!("{}/v1/auth/start", srv.base_url))
        .json(&json!({ "email": "rob@example.com" }))
        .send()
        .await
        .unwrap();
    assert_eq!(fail.status(), 502);

    // Expired challenge in DB is rejected
    let code_hash = taskrx_relay::auth::sha256_hex("123456");
    srv.state
        .db
        .upsert_challenge("expired@example.com", &code_hash, 1, 1)
        .unwrap();
    let expired = srv
        .client
        .post(format!("{}/v1/auth/verify", srv.base_url))
        .json(&json!({ "email": "expired@example.com", "code": "123456" }))
        .send()
        .await
        .unwrap();
    assert_eq!(expired.status(), 401);
}

#[tokio::test]
async fn events_push_dedup_pagination_user_isolation_and_e2ee_sync() {
    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        ..RelayConfig::default()
    })
    .await;

    let desktop = login_device(&srv, "alice@example.com", Some("desktop")).await;
    let alice_token = desktop["token"].as_str().unwrap();
    let alice_uid = desktop["userId"].as_str().unwrap();

    let bob = login_device(&srv, "bob@example.com", Some("android")).await;
    let bob_token = bob["token"].as_str().unwrap();

    // Alice encrypts 3 events locally in an EventStore and pushes them
    let master_key = MasterKey::generate();
    let alice_store = EventStore::open_in_memory(master_key.clone(), "dev-desktop").unwrap();
    let inst_id = instance_id_for("rem-1", 10_000);
    let evs = alice_store
        .append_local_batch(
            vec![
                DomainEvent::ReminderCreated {
                    reminder_id: "rem-1".to_string(),
                    user_id: alice_uid.to_string(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Medication,
                    name: "Lisinopril".to_string(),
                    rxcui: Some("29046".to_string()),
                    dosage: Some("10mg".to_string()),
                    instructions: None,
                    schedule: ScheduleTimes::Daily {
                        times: vec!["08:00".to_string()],
                    },
                    timezone_policy: TimezonePolicy::default(),
                    priority: Priority::Normal,
                    tags: vec![],
                    pills_remaining: Some(30.0),
                    pills_per_dose: Some(1.0),
                    refill_reminder_days: Some(7),
                    caregiver_ids: vec![],
                    active: true,
                    pauses: vec![],
                    overrides: vec![],
                    notice_rules: vec![],
                    created_at: 1_000,
                    updated_at: 1_000,
                },
                DomainEvent::OccurrenceAnswered {
                    instance_id: inst_id.clone(),
                    reminder_id: "rem-1".to_string(),
                    user_id: alice_uid.to_string(),
                    reminder_kind: ReminderKind::Medication,
                    scheduled_time: 10_000,
                    status: InstanceStatus::Completed,
                    completed_at: Some(10_050),
                    snoozed_until: None,
                    snooze_count_delta: 0,
                    notes: None,
                    units_consumed: None,
                    created_at: 10_000,
                    updated_at: 10_050,
                },
            ],
            10_100,
        )
        .unwrap();

    let push1: Value = srv
        .client
        .post(format!("{}/v1/events", srv.base_url))
        .bearer_auth(alice_token)
        .json(&json!({ "events": evs }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(push1["latestSeq"], 2);
    assert_eq!(push1["acks"][0]["serverSeq"], 1);
    assert_eq!(push1["acks"][1]["serverSeq"], 2);

    // Re-pushing event 1 + a new event 3 is idempotent (event 1 keeps serverSeq=1, new event gets 3)
    let ev3 = alice_store
        .answer_occurrence(
            AnswerOccurrenceInput {
                instance_id: instance_id_for("rem-1", 20_000),
                reminder_id: "rem-1".to_string(),
                user_id: alice_uid.to_string(),
                reminder_kind: ReminderKind::Medication,
                scheduled_time: 20_000,
                status: InstanceStatus::Completed,
                completed_at: Some(20_050),
                snoozed_until: None,
                snooze_count_delta: 0,
                notes: None,
                units_consumed: None,
                created_at: 20_000,
                updated_at: 20_050,
            },
            20_100,
        )
        .unwrap();

    let push2: Value = srv
        .client
        .post(format!("{}/v1/events", srv.base_url))
        .bearer_auth(alice_token)
        .json(&json!({ "events": [evs[0], ev3] }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(push2["latestSeq"], 3);
    assert_eq!(push2["acks"][0]["serverSeq"], 1);
    assert_eq!(push2["acks"][1]["serverSeq"], 3);

    // Paginated GET /v1/events
    let page1: Value = srv
        .client
        .get(format!("{}/v1/events?after=0&limit=2", srv.base_url))
        .bearer_auth(alice_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(page1["latestSeq"], 3);
    assert_eq!(page1["hasMore"], true);
    assert_eq!(page1["events"].as_array().unwrap().len(), 2);
    assert_eq!(page1["events"][0]["serverSeq"], 1);
    assert_eq!(page1["events"][1]["serverSeq"], 2);

    let page2: Value = srv
        .client
        .get(format!("{}/v1/events?after=2&limit=2", srv.base_url))
        .bearer_auth(alice_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(page2["latestSeq"], 3);
    assert_eq!(page2["hasMore"], false);
    assert_eq!(page2["events"].as_array().unwrap().len(), 1);
    assert_eq!(page2["events"][0]["serverSeq"], 3);

    // Bob sees 0 of Alice's events
    let bob_pull: Value = srv
        .client
        .get(format!("{}/v1/events?after=0", srv.base_url))
        .bearer_auth(bob_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(bob_pull["latestSeq"], 0);
    assert_eq!(bob_pull["events"].as_array().unwrap().len(), 0);

    // Alice's second device decrypts pulled events into an independent EventStore
    let all_pull: Value = srv
        .client
        .get(format!("{}/v1/events?after=0", srv.base_url))
        .bearer_auth(alice_token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pulled_wire: Vec<taskrx_core::events::WireEvent> =
        serde_json::from_value(all_pull["events"].clone()).unwrap();

    let alice_phone = EventStore::open_in_memory(master_key, "dev-android").unwrap();
    let ingest = alice_phone.ingest_remote(&pulled_wire).unwrap();
    assert_eq!(ingest.accepted, 3);
    assert_eq!(ingest.rejected, 0);
    let rem = alice_phone.get_reminder("rem-1").unwrap().unwrap();
    assert_eq!(rem.name, "Lisinopril");
    assert_eq!(rem.pills_remaining, Some(28.0));
}

#[tokio::test]
async fn e2ee_sync_preserves_fixed_zone_spacing_rules_and_anchored_plans() {
    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        ..RelayConfig::default()
    })
    .await;

    let desktop = login_device(&srv, "phase4@example.com", Some("desktop")).await;
    let token = desktop["token"].as_str().unwrap();
    let uid = desktop["userId"].as_str().unwrap();

    let master_key = MasterKey::generate();
    let device_a = EventStore::open_in_memory(master_key.clone(), "dev-desktop").unwrap();

    let mut pushed = device_a
        .append_local_batch(
            vec![
                DomainEvent::ReminderCreated {
                    reminder_id: "rem-thyroid".to_string(),
                    user_id: uid.to_string(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Medication,
                    name: "Levothyroxine".to_string(),
                    rxcui: None,
                    dosage: Some("50mcg".to_string()),
                    instructions: None,
                    schedule: ScheduleTimes::Daily {
                        times: vec!["07:00".to_string()],
                    },
                    timezone_policy: TimezonePolicy::FixedZone {
                        zone_id: "America/New_York".to_string(),
                    },
                    priority: Priority::Normal,
                    tags: vec![],
                    pills_remaining: Some(30.0),
                    pills_per_dose: Some(1.0),
                    refill_reminder_days: Some(7),
                    caregiver_ids: vec![],
                    active: true,
                    pauses: vec![],
                    overrides: vec![],
                    notice_rules: vec![],
                    created_at: 1_000,
                    updated_at: 1_000,
                },
                DomainEvent::ReminderCreated {
                    reminder_id: "rem-calcium".to_string(),
                    user_id: uid.to_string(),
                    profile_id: default_profile_id(),
                    kind: ReminderKind::Medication,
                    name: "Calcium".to_string(),
                    rxcui: None,
                    dosage: Some("500mg".to_string()),
                    instructions: None,
                    schedule: ScheduleTimes::Daily {
                        times: vec!["07:00".to_string()],
                    },
                    timezone_policy: TimezonePolicy::FollowLocalClock,
                    priority: Priority::Normal,
                    tags: vec![],
                    pills_remaining: None,
                    pills_per_dose: Some(1.0),
                    refill_reminder_days: None,
                    caregiver_ids: vec![],
                    active: true,
                    pauses: vec![],
                    overrides: vec![],
                    notice_rules: vec![],
                    created_at: 1_001,
                    updated_at: 1_001,
                },
            ],
            1_100,
        )
        .unwrap();

    let rule_ev = device_a
        .upsert_spacing_rule(
            &SpacingRule {
                id: "rule-thyroid-calcium".to_string(),
                user_id: uid.to_string(),
                profile_id: default_profile_id(),
                reminder_a_id: "rem-thyroid".to_string(),
                reminder_b_id: "rem-calcium".to_string(),
                min_gap_minutes: 240,
                label: Some("Take 4 hours apart".to_string()),
                active: true,
                created_at: 1_200,
                updated_at: 1_200,
            },
            1_200,
        )
        .unwrap();
    pushed.push(rule_ev);

    let plan_ev = device_a
        .upsert_plan(
            &Plan {
                id: "plan-prep".to_string(),
                user_id: uid.to_string(),
                profile_id: default_profile_id(),
                name: "Procedure prep".to_string(),
                anchor_at: 1_800_000_000_000,
                anchor_date: Some("2027-01-15".to_string()),
                steps: vec![PlanStep {
                    id: "step-1".to_string(),
                    reminder_id: "rem-calcium".to_string(),
                    offset: PlanStepOffset::CivilDayTime {
                        offset_days: -1,
                        time: "18:00".to_string(),
                    },
                    action: PlanStepAction::UpdateSchedule,
                    label: Some("Evening before".to_string()),
                }],
                active: true,
                created_at: 1_300,
                updated_at: 1_300,
            },
            1_300,
        )
        .unwrap();
    pushed.push(plan_ev);

    let push_res: Value = srv
        .client
        .post(format!("{}/v1/events", srv.base_url))
        .bearer_auth(token)
        .json(&json!({ "events": pushed }))
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(push_res["latestSeq"], 4);

    let pull_res: Value = srv
        .client
        .get(format!("{}/v1/events?after=0", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let pulled_wire: Vec<taskrx_core::events::WireEvent> =
        serde_json::from_value(pull_res["events"].clone()).unwrap();
    assert_eq!(pulled_wire.len(), 4);

    let device_b = EventStore::open_in_memory(master_key, "dev-android").unwrap();
    let ingest = device_b.ingest_remote(&pulled_wire).unwrap();
    assert_eq!(ingest.accepted, 4);
    assert_eq!(ingest.rejected, 0);

    let thyroid = device_b.get_reminder("rem-thyroid").unwrap().unwrap();
    assert_eq!(
        thyroid.timezone_policy,
        TimezonePolicy::FixedZone {
            zone_id: "America/New_York".to_string()
        }
    );
    let calcium = device_b.get_reminder("rem-calcium").unwrap().unwrap();
    assert_eq!(calcium.timezone_policy, TimezonePolicy::FollowLocalClock);

    let rules = device_b
        .list_spacing_rules(uid, Some(&default_profile_id()), false)
        .unwrap();
    assert_eq!(rules.len(), 1);
    assert_eq!(rules[0].id, "rule-thyroid-calcium");
    assert_eq!(rules[0].min_gap_minutes, 240);
    assert_eq!(rules[0].label.as_deref(), Some("Take 4 hours apart"));

    let plans = device_b
        .list_plans(uid, Some(&default_profile_id()), false)
        .unwrap();
    assert_eq!(plans.len(), 1);
    assert_eq!(plans[0].id, "plan-prep");
    assert_eq!(plans[0].name, "Procedure prep");
    assert_eq!(plans[0].anchor_date.as_deref(), Some("2027-01-15"));
    assert_eq!(plans[0].steps.len(), 1);
    assert_eq!(plans[0].steps[0].reminder_id, "rem-calcium");
}

#[tokio::test]
async fn sse_stream_flushes_missed_events_streams_live_deltas_mailbox_notices_and_keepalive() {
    // Spawn JMAP stub for mailbox poll
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let jmap_addr = listener.local_addr().unwrap();
    let jmap_base = format!("http://{jmap_addr}");
    let jmap_api = format!("{jmap_base}/jmap/api/");

    let jmap_app = Router::new()
        .route(
            "/jmap/session",
            get({
                let jmap_api = jmap_api.clone();
                move || {
                    let jmap_api = jmap_api.clone();
                    async move {
                        axum::Json(json!({
                            "apiUrl": jmap_api,
                            "primaryAccounts": { "urn:ietf:params:jmap:mail": "acct-1" }
                        }))
                    }
                }
            }),
        )
        .route(
            "/jmap/api/",
            post(|| async {
                axum::Json(json!({
                    "methodResponses": [[
                        "Email/get",
                        {
                            "list": [{
                                "id": "jmap-mail-99",
                                "subject": "Prescription Ready",
                                "receivedAt": "2026-11-13T09:05:00Z",
                                "from": [{ "email": "rx@pharmacy.example" }],
                                "textBody": [{ "partId": "1" }],
                                "bodyValues": {
                                    "1": { "value": "Your refill is ready on November 15." }
                                }
                            }]
                        },
                        "g"
                    ]]
                }))
            }),
        );
    tokio::spawn(async move {
        axum::serve(listener, jmap_app).await.unwrap();
    });

    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        mailbox_jmap_token: Some("jmap-poll-token".to_string()),
        jmap_session_url: format!("{jmap_base}/jmap/session"),
        sse_keepalive_interval: Duration::from_millis(80),
        ..RelayConfig::default()
    })
    .await;

    let session = login_device(&srv, "sse@example.com", Some("desktop")).await;
    let token = session["token"].as_str().unwrap();
    let uid = session["userId"].as_str().unwrap();

    let key = MasterKey::generate();
    let store_a = EventStore::open_in_memory(key.clone(), "dev-a").unwrap();
    let store_b = EventStore::open_in_memory(key.clone(), "dev-b").unwrap();

    // Register mailbox pubkey + watched sender
    let mb_cfg = srv
        .client
        .put(format!("{}/v1/mailbox/config", srv.base_url))
        .bearer_auth(token)
        .json(&json!({
            "mailboxPubkey": key.mailbox_pubkey_base64(),
            "watchedEmails": ["RX@Pharmacy.Example"]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(mb_cfg.status(), 200);

    // Push 2 initial events (seqs 1 and 2)
    let ev12 = store_a
        .append_local_batch(
            vec![
                DomainEvent::WatchedSourceUpserted {
                    source_id: "ws-1".to_string(),
                    user_id: uid.to_string(),
                    kind: SourceKind::Email,
                    value: "rx@pharmacy.example".to_string(),
                    label: "Pharmacy".to_string(),
                    created_at: 100,
                    updated_at: 100,
                },
                DomainEvent::NoticeRecorded {
                    notice_id: "n-initial".to_string(),
                    user_id: uid.to_string(),
                    source_kind: SourceKind::Email,
                    source_value: "rx@pharmacy.example".to_string(),
                    title: "Initial".to_string(),
                    sentence: None,
                    received_at: 200,
                    external_id: None,
                    resolution: NoticeResolution::None,
                    resolved_at: None,
                    created_at: 200,
                    updated_at: 200,
                },
            ],
            200,
        )
        .unwrap();

    srv.client
        .post(format!("{}/v1/events", srv.base_url))
        .bearer_auth(token)
        .json(&json!({ "events": ev12 }))
        .send()
        .await
        .unwrap();

    // Connect SSE stream starting after seq 1 (should flush seq 2 immediately)
    let mut sse_resp = srv
        .client
        .get(format!("{}/v1/stream?after=1", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap();
    assert_eq!(sse_resp.status(), 200);
    assert!(
        sse_resp
            .headers()
            .get(reqwest::header::CONTENT_TYPE)
            .unwrap()
            .to_str()
            .unwrap()
            .starts_with("text/event-stream")
    );

    let mut buffer = String::new();
    let mut frames: Vec<String> = Vec::new();

    async fn read_until_frames(
        resp: &mut reqwest::Response,
        buf: &mut String,
        frames: &mut Vec<String>,
        target_delta_count: usize,
        need_keepalive: bool,
    ) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(3);
        loop {
            let delta_count = frames.iter().filter(|f| f.contains("event: delta")).count();
            let has_keepalive = frames.iter().any(|f| f.starts_with(": keepalive"));
            if delta_count >= target_delta_count && (!need_keepalive || has_keepalive) {
                return;
            }
            let remaining = deadline.saturating_duration_since(tokio::time::Instant::now());
            assert!(!remaining.is_zero(), "Timed out waiting for SSE frames; got: {frames:?}");
            let chunk = tokio::time::timeout(remaining, resp.chunk())
                .await
                .expect("chunk timeout")
                .expect("chunk read")
                .expect("stream ended unexpectedly");
            buf.push_str(&String::from_utf8_lossy(&chunk));
            while let Some(pos) = buf.find("\n\n") {
                let frame = buf[..pos].to_string();
                buf.drain(..pos + 2);
                frames.push(frame);
            }
        }
    }

    // Receive catch-up seq 2 + at least one keepalive
    read_until_frames(&mut sse_resp, &mut buffer, &mut frames, 1, true).await;

    // Push live event (seq 3)
    let ev3 = store_a
        .append_local(
            DomainEvent::NoticeResolved {
                notice_id: "n-initial".to_string(),
                resolution: NoticeResolution::Dismissed,
                resolved_at: Some(300),
                updated_at: 300,
            },
            300,
        )
        .unwrap();
    srv.client
        .post(format!("{}/v1/events", srv.base_url))
        .bearer_auth(token)
        .json(&json!({ "events": [ev3] }))
        .send()
        .await
        .unwrap();

    // Poll mailbox -> seals email notice (seq 4) and broadcasts over SSE!
    let poll_rep = poll_once(&srv.state, 1_794_560_700_000).await.unwrap();
    assert_eq!(poll_rep.stored, 1);

    read_until_frames(&mut sse_resp, &mut buffer, &mut frames, 3, true).await;

    let deltas: Vec<taskrx_core::events::WireEvent> = frames
        .iter()
        .filter(|f| f.contains("event: delta"))
        .map(|f| {
            let data_line = f
                .lines()
                .find_map(|line| line.strip_prefix("data: "))
                .expect("data line");
            serde_json::from_str(data_line).unwrap()
        })
        .collect();

    assert_eq!(deltas.len(), 3);
    assert_eq!(deltas[0].server_seq, Some(2));
    assert_eq!(deltas[1].server_seq, Some(3));
    assert_eq!(deltas[2].server_seq, Some(4));
    assert_eq!(deltas[2].kind, "sealed_notice_v1");

    // Device B ingests seq 4 sealed notice directly from SSE stream!
    let ingest = store_b.ingest_remote(&deltas).unwrap();
    assert_eq!(ingest.accepted, 3);
    let notices = store_b.list_notices(uid, None).unwrap();
    let jmap_notice = notices
        .iter()
        .find(|n| n.external_id.as_deref() == Some("jmap-mail-99"))
        .expect("mailbox notice projected on Device B");
    assert_eq!(jmap_notice.title, "Prescription Ready");
    assert_eq!(
        jmap_notice.sentence.as_deref(),
        Some("Your refill is ready on November 15.")
    );
}

#[tokio::test]
async fn mailbox_config_validates_pubkey_and_replaces_senders() {
    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        ..RelayConfig::default()
    })
    .await;
    let session = login_device(&srv, "mb@example.com", None).await;
    let token = session["token"].as_str().unwrap();
    let uid = session["userId"].as_str().unwrap();

    // Wrong length (16 bytes) -> 400
    let short_pk = BASE64.encode([7u8; 16]);
    let bad = srv
        .client
        .put(format!("{}/v1/mailbox/config", srv.base_url))
        .bearer_auth(token)
        .json(&json!({ "mailboxPubkey": short_pk, "watchedEmails": [] }))
        .send()
        .await
        .unwrap();
    assert_eq!(bad.status(), 400);

    // Valid 32-byte key normalizes and deduplicates emails, then replaces on second PUT
    let good_pk = BASE64.encode([9u8; 32]);
    let ok1 = srv
        .client
        .put(format!("{}/v1/mailbox/config", srv.base_url))
        .bearer_auth(token)
        .json(&json!({
            "mailboxPubkey": good_pk,
            "watchedEmails": ["  Alice@Clinic.ORG ", "alice@clinic.org", "Billing@Lab.NET"]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok1.status(), 200);
    assert_eq!(
        srv.state.db.list_user_watched_emails(uid).unwrap(),
        vec!["alice@clinic.org", "billing@lab.net"]
    );

    let ok2 = srv
        .client
        .put(format!("{}/v1/mailbox/config", srv.base_url))
        .bearer_auth(token)
        .json(&json!({
            "mailboxPubkey": good_pk,
            "watchedEmails": ["only@new.example"]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(ok2.status(), 200);
    assert_eq!(
        srv.state.db.list_user_watched_emails(uid).unwrap(),
        vec!["only@new.example"]
    );

    let me: Value = srv
        .client
        .get(format!("{}/v1/auth/me", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(me["hasMailboxPubkey"], true);
}

#[tokio::test]
async fn rxnorm_proxy_searches_looks_up_and_handles_upstream_errors() {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let rxnorm_base = format!("http://{addr}/REST");

    let app = Router::new()
        .route(
            "/REST/approximateTerm.json",
            get(|| async {
                let mut candidates = Vec::new();
                for idx in 1..=12 {
                    candidates.push(json!({
                        "rxcui": format!("{idx}"),
                        "name": format!("Drug {idx}")
                    }));
                }
                candidates.insert(0, json!({ "rxcui": "", "name": "Missing id" }));
                axum::Json(json!({
                    "approximateGroup": { "candidate": candidates }
                }))
            }),
        )
        .route(
            "/REST/rxcui/{rxcui}/properties.json",
            get(|axum::extract::Path(id): axum::extract::Path<String>| async move {
                if id == "29046" {
                    axum::Json(json!({
                        "properties": { "rxcui": "29046", "name": "Lisinopril" }
                    }))
                } else {
                    axum::Json(json!({}))
                }
            }),
        );
    tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });

    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        rxnorm_base_url: rxnorm_base,
        ..RelayConfig::default()
    })
    .await;
    let session = login_device(&srv, "rx@example.com", None).await;
    let token = session["token"].as_str().unwrap();

    // Search caps at 10 results and filters invalid candidates
    let search_res: Value = srv
        .client
        .get(format!("{}/v1/rxnorm/search?q=lisinopril", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    let items = search_res["results"].as_array().unwrap();
    assert_eq!(items.len(), 10);
    assert_eq!(items[0], json!({ "rxcui": "1", "name": "Drug 1" }));
    assert_eq!(items[9], json!({ "rxcui": "10", "name": "Drug 10" }));

    // Empty query returns []
    let empty_res: Value = srv
        .client
        .get(format!("{}/v1/rxnorm/search?q=   ", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(empty_res, json!({ "results": [] }));

    // Found rxcui
    let found: Value = srv
        .client
        .get(format!("{}/v1/rxnorm/rxcui/29046", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(
        found,
        json!({ "result": { "rxcui": "29046", "name": "Lisinopril" } })
    );

    // Missing rxcui -> {"result": null}
    let missing: Value = srv
        .client
        .get(format!("{}/v1/rxnorm/rxcui/99999", srv.base_url))
        .bearer_auth(token)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(missing, json!({ "result": null }));

    // Upstream failure gracefully falls back to empty results / null
    let srv_down = spawn_relay(RelayConfig {
        dev_echo_code: true,
        rxnorm_base_url: "http://127.0.0.1:1/REST".to_string(),
        ..RelayConfig::default()
    })
    .await;
    let down_session = login_device(&srv_down, "down@example.com", None).await;
    let down_tok = down_session["token"].as_str().unwrap();

    let down_search: Value = srv_down
        .client
        .get(format!("{}/v1/rxnorm/search?q=aspirin", srv_down.base_url))
        .bearer_auth(down_tok)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(down_search, json!({ "results": [] }));

    let down_lookup: Value = srv_down
        .client
        .get(format!("{}/v1/rxnorm/rxcui/1191", srv_down.base_url))
        .bearer_auth(down_tok)
        .send()
        .await
        .unwrap()
        .json()
        .await
        .unwrap();
    assert_eq!(down_lookup, json!({ "result": null }));
}

#[tokio::test]
async fn events_rejects_malformed_wire_event_fields() {
    let srv = spawn_relay(RelayConfig {
        dev_echo_code: true,
        ..RelayConfig::default()
    })
    .await;
    let session = login_device(&srv, "bad@example.com", None).await;
    let token = session["token"].as_str().unwrap();

    let resp = srv
        .client
        .post(format!("{}/v1/events", srv.base_url))
        .bearer_auth(token)
        .json(&json!({
            "events": [{
                "eventId": "",
                "hlcWallMs": 1000,
                "hlcCounter": 0,
                "deviceId": "dev-1",
                "kind": "e2ee_v1",
                "nonce": "abc",
                "ciphertext": "def"
            }]
        }))
        .send()
        .await
        .unwrap();
    assert_eq!(resp.status(), 400);
}
