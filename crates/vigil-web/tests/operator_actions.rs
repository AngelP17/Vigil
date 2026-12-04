use axum::body::{to_bytes, Body};
use axum::http::{Request, StatusCode};
use axum::response::Response;
use serde_json::{json, Value};
use std::sync::Arc;
use tokio::sync::{broadcast, Mutex, RwLock};
use tower::ServiceExt;
use vigil_core::incidents::create_incident;
use vigil_core::{create_operator, init_sqlite_pool, ForgeStore, Incident};
use vigil_web::{create_router, AppState};

async fn body(response: Response) -> anyhow::Result<Value> {
    Ok(serde_json::from_slice(
        &to_bytes(response.into_body(), 1024 * 1024).await?,
    )?)
}

fn action_request(
    id: &str,
    token: Option<&str>,
    action: &str,
    note: &str,
) -> anyhow::Result<Request<Body>> {
    let mut request = Request::post(format!("/api/incidents/{id}/actions"))
        .header("content-type", "application/json");
    if let Some(token) = token {
        request = request.header("authorization", format!("Bearer {token}"));
    }
    Ok(request.body(Body::from(
        json!({"action_type": action, "note": note, "taken_by": "operator-a"}).to_string(),
    ))?)
}

async fn get(app: axum::Router, path: String, token: &str) -> anyhow::Result<Response> {
    Ok(app
        .oneshot(
            Request::get(path)
                .header("authorization", format!("Bearer {token}"))
                .body(Body::empty())?,
        )
        .await?)
}

#[tokio::test]
async fn operator_actions_are_recorded_under_the_authenticated_tenant() -> anyhow::Result<()> {
    let dir = tempfile::tempdir()?;
    let store = ForgeStore::new(dir.path().join("sled"))?;
    let db = init_sqlite_pool(dir.path().join("vigil.db")).await?;
    sqlx::query(
        "INSERT INTO tenants (id, name) VALUES ('plant-a', 'Plant A'), ('plant-b', 'Plant B')",
    )
    .execute(&db)
    .await?;
    create_operator(&db, "operator-a", "fixture-password", "operator", "plant-a").await?;

    let mut incident = Incident::new(
        None,
        "temperature",
        "high",
        "Press",
        "Temperature excursion",
        "Inspect press",
    );
    incident.tenant_id = Some("plant-a".to_string());
    let own_id = create_incident(&db, incident).await?;
    let mut other = Incident::new(
        None,
        "temperature",
        "high",
        "Filler",
        "Temperature excursion",
        "Inspect filler",
    );
    other.tenant_id = Some("plant-b".to_string());
    let other_id = create_incident(&db, other).await?;

    let (tx, _rx) = broadcast::channel(8);
    let app = create_router(Arc::new(AppState {
        store: Arc::new(Mutex::new(store)),
        db: db.clone(),
        node_id: "test".to_string(),
        tx,
        require_auth: true,
        enforce_tenant_scope: true,
        gossip: Arc::new(vigil_p2p::GossipEngine::new("test".to_string())),
        mesh_token: None,
        slack_webhook: Arc::new(RwLock::new(None)),
    }));

    let unauthorized = app
        .clone()
        .oneshot(action_request(&own_id, None, "acknowledge", "on site")?)
        .await?;
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let login = app
        .clone()
        .oneshot(
            Request::post("/api/auth/login")
                .header("content-type", "application/json")
                .body(Body::from(
                    json!({"username": "operator-a", "password": "fixture-password"}).to_string(),
                ))?,
        )
        .await?;
    assert_eq!(login.status(), StatusCode::OK);
    let session = body(login).await?;
    let token = session["token"].as_str().expect("session token");
    assert_eq!(session["tenant_id"], "plant-a");

    let list = get(app.clone(), "/api/incidents".to_string(), token).await?;
    assert_eq!(list.status(), StatusCode::OK);
    let items = body(list).await?;
    let items = items.as_array().expect("incident list");
    assert_eq!(items.len(), 1);
    assert_eq!(items[0]["id"], own_id);

    let outside_tenant = get(app.clone(), format!("/api/incidents/{other_id}"), token).await?;
    assert_eq!(outside_tenant.status(), StatusCode::NOT_FOUND);
    let outside_action = app
        .clone()
        .oneshot(action_request(
            &other_id,
            Some(token),
            "acknowledge",
            "on site",
        )?)
        .await?;
    assert_eq!(outside_action.status(), StatusCode::NOT_FOUND);
    let (outside_count,): (i64,) =
        sqlx::query_as("SELECT COUNT(*) FROM operator_actions WHERE incident_id = ?1")
            .bind(&other_id)
            .fetch_one(&db)
            .await?;
    assert_eq!(outside_count, 0);

    for (i, (action, expected_status, note)) in [
        ("acknowledge", "acknowledged", "on site"),
        ("assign_maintenance", "assigned", "maintenance scheduled"),
        ("reroute", "assigned", "line rerouted"),
        ("override", "acknowledged", "approved inspection"),
        ("resolve", "resolved", "temperature normalized"),
    ]
    .into_iter()
    .enumerate()
    {
        let response = app
            .clone()
            .oneshot(action_request(&own_id, Some(token), action, note)?)
            .await?;
        assert_eq!(response.status(), StatusCode::OK, "{action}");

        let detail = get(app.clone(), format!("/api/incidents/{own_id}"), token).await?;
        assert_eq!(detail.status(), StatusCode::OK);
        let detail = body(detail).await?;
        assert_eq!(detail["incident"]["status"], expected_status);
        let actions = detail["actions"].as_array().expect("actions");
        assert_eq!(actions.len(), i + 1);
        assert!(actions.iter().any(|record| {
            record["action_type"] == action
                && record["note"] == note
                && record["taken_by"] == "operator-a"
                && record["created_at"].as_str().is_some()
        }));
    }
    Ok(())
}
