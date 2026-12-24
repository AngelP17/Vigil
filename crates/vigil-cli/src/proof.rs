//! `vigil proof`: runs Vigil's core claims end to end in a throwaway workspace
//! and writes a PASS/FAIL verdict per claim to `<out>/proof.json`.

use anyhow::{anyhow, Context, Result};
use serde_json::{json, Value};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{broadcast, Mutex, RwLock};
use vigil_core::audit::get_replay;
use vigil_core::incidents::list_incidents;
use vigil_core::simulation::seed_demo_environment;
use vigil_core::types::DataNode;
use vigil_core::{init_sqlite_pool, merkle, run_incident_pipeline, ForgeStore};

const VERIFIED: &str = "Valid Merkle path - data untampered";
const FAILED: &str = "Merkle verification failed";
const EXPECTED_PATTERNS: [&str; 3] = ["temp_spike", "vibration_anomaly", "multi_machine_cascade"];

struct Check {
    name: &'static str,
    claim: &'static str,
    passed: bool,
    detail: String,
    millis: u128,
}

async fn run_check<F, Fut>(checks: &mut Vec<Check>, name: &'static str, claim: &'static str, f: F)
where
    F: FnOnce() -> Fut,
    Fut: std::future::Future<Output = Result<String>>,
{
    let started = Instant::now();
    let (passed, detail) = match f().await {
        Ok(detail) => (true, detail),
        Err(error) => (false, format!("{error:#}")),
    };
    let millis = started.elapsed().as_millis();
    println!("{} {name}: {detail}", if passed { "PASS" } else { "FAIL" });
    checks.push(Check {
        name,
        claim,
        passed,
        detail,
        millis,
    });
}

pub async fn run(out_dir: &str) -> Result<bool> {
    let work = tempfile::tempdir()?;
    let pool = init_sqlite_pool(work.path().join("vigil.db")).await?;
    let store = ForgeStore::new(work.path().join("sled"))?;
    let mut checks = Vec::new();

    run_check(
        &mut checks,
        "detection",
        "Three v1 incident patterns are detected from noisy multi-source demo data",
        || async {
            seed_demo_environment(&pool, &store, work.path().join("data")).await?;
            let summary = run_incident_pipeline(&pool, &store).await?;
            let incidents = list_incidents(&pool).await?;
            let missing: Vec<&str> = EXPECTED_PATTERNS
                .iter()
                .copied()
                .filter(|pattern| {
                    !incidents
                        .iter()
                        .any(|i| i.incident_type.as_deref() == Some(pattern))
                })
                .collect();
            if !missing.is_empty() {
                return Err(anyhow!("patterns not detected: {}", missing.join(", ")));
            }
            Ok(format!(
                "{} incidents from {} events, {} rejected as invalid; all of {} present",
                incidents.len(),
                summary.events_processed,
                summary.invalid_events,
                EXPECTED_PATTERNS.join(", ")
            ))
        },
    )
    .await;

    run_check(
        &mut checks,
        "replay_verifies",
        "Every incident replay re-verifies its stored audit entries",
        || async {
            let incidents = list_incidents(&pool).await?;
            if incidents.is_empty() {
                return Err(anyhow!("no incidents to replay"));
            }
            for incident in &incidents {
                let replay = get_replay(&pool, &incident.id).await?;
                if replay["verification"] != VERIFIED {
                    return Err(anyhow!(
                        "incident {} replay reported {}",
                        incident.id,
                        replay["verification"]
                    ));
                }
            }
            Ok(format!(
                "{} of {} replays verified",
                incidents.len(),
                incidents.len()
            ))
        },
    )
    .await;

    run_check(&mut checks, "replay_detects_tampering", "Editing stored evidence makes that incident's replay fail verification", || async {
        let incidents = list_incidents(&pool).await?;
        let target = incidents.first().context("no incident to tamper with")?;
        let (audit_id, snapshot): (String, String) = sqlx::query_as(
            "SELECT id, inputs_snapshot_json FROM decision_audit_log WHERE incident_id = ?1 AND stage = 'detect' LIMIT 1",
        )
        .bind(&target.id)
        .fetch_one(&pool)
        .await?;
        let mut value: Value = serde_json::from_str(&snapshot)?;
        let timeline = value["timeline"].as_array_mut().context("snapshot has no timeline")?;
        let first = timeline.first_mut().context("timeline is empty")?;
        first["tampered_by_proof"] = json!(true);
        sqlx::query("UPDATE decision_audit_log SET inputs_snapshot_json = ?1 WHERE id = ?2")
            .bind(value.to_string())
            .bind(&audit_id)
            .execute(&pool)
            .await?;

        let tampered = get_replay(&pool, &target.id).await?;
        if tampered["verification"] != FAILED {
            return Err(anyhow!("tampered replay reported {}", tampered["verification"]));
        }
        for other in incidents.iter().skip(1) {
            if get_replay(&pool, &other.id).await?["verification"] != VERIFIED {
                return Err(anyhow!("untouched incident {} stopped verifying", other.id));
            }
        }
        Ok(format!("edited incident {} failed; {} untouched incidents still verified", target.id, incidents.len() - 1))
    })
    .await;

    run_check(
        &mut checks,
        "telemetry_chains_verify",
        "Every sensor's telemetry forms an intact SHA3-256 hash chain",
        || async {
            let heads = store.sensor_heads()?;
            if heads.is_empty() {
                return Err(anyhow!("no telemetry chains"));
            }
            let mut records = 0;
            for (sensor, _) in &heads {
                let (count, _) = merkle::verify_chain(sensor, &store)
                    .with_context(|| format!("chain {sensor}"))?;
                records += count;
            }
            Ok(format!(
                "{} sensors, {} records verified",
                heads.len(),
                records
            ))
        },
    )
    .await;

    run_check(
        &mut checks,
        "telemetry_detects_tampering",
        "Editing a stored telemetry value breaks verification of that sensor's chain",
        || async {
            let (sensor, _) = store
                .sensor_heads()?
                .into_iter()
                .next()
                .context("no sensors")?;
            let history = store.get_history(&sensor, 3)?;
            let victim: &DataNode = history
                .get(1)
                .or(history.first())
                .context("chain too short")?;
            let mut edited = victim.clone();
            edited.value += 1.0;
            // The same edit by someone who also recomputes the record's own hash.
            let rehashed = DataNode::new(
                &victim.sensor_id,
                edited.value,
                victim.timestamp_ns,
                victim.parent_hash.clone(),
            );
            let mut detail = String::new();
            for (edit, record) in [("edited", &edited), ("edited and re-hashed", &rehashed)] {
                store.get_db().insert(
                    format!("data:{}", victim.data_hash).as_bytes(),
                    bincode::serialize(record)?,
                )?;
                match merkle::verify_chain(&sensor, &store) {
                    Ok(_) => return Err(anyhow!("{edit} record in {sensor} still verified")),
                    Err(error) => detail = error.to_string(),
                }
            }
            Ok(format!(
                "edited a record in {sensor}, with and without a recomputed hash; verifier reported: {detail}"
            ))
        },
    )
    .await;

    run_check(
        &mut checks,
        "mesh_announcements",
        "Two Vigil nodes see each other through HTTP mesh announcements",
        || async { mesh_round_trip().await },
    )
    .await;

    let passed = checks.iter().all(|check| check.passed);
    let report = json!({
        "project": "vigil",
        "version": env!("CARGO_PKG_VERSION"),
        "generated_at": chrono::Utc::now().to_rfc3339(),
        "commit": std::env::var("GITHUB_SHA").ok(),
        "verdict": if passed { "PASS" } else { "FAIL" },
        "checks": checks.iter().map(|c| json!({
            "name": c.name,
            "claim": c.claim,
            "status": if c.passed { "PASS" } else { "FAIL" },
            "detail": c.detail,
            "duration_ms": c.millis,
        })).collect::<Vec<_>>(),
    });
    std::fs::create_dir_all(out_dir)?;
    let path = Path::new(out_dir).join("proof.json");
    std::fs::write(&path, serde_json::to_string_pretty(&report)?)?;
    println!(
        "{} written to {}",
        report["verdict"].as_str().unwrap_or_default(),
        path.display()
    );
    Ok(passed)
}

async fn node(dir: &Path, id: &str) -> Result<Arc<vigil_web::AppState>> {
    let store = ForgeStore::new(dir.join(format!("{id}-sled")))?;
    store.put(&format!("{id}-temp"), 70.0, 1)?;
    let (tx, _rx) = broadcast::channel(8);
    Ok(Arc::new(vigil_web::AppState {
        store: Arc::new(Mutex::new(store)),
        db: init_sqlite_pool(dir.join(format!("{id}.db"))).await?,
        node_id: id.to_string(),
        tx,
        require_auth: false,
        enforce_tenant_scope: false,
        gossip: Arc::new(vigil_p2p::GossipEngine::new(id.to_string())),
        mesh_token: Some("proof".to_string()),
        slack_webhook: Arc::new(RwLock::new(None)),
    }))
}

async fn mesh_round_trip() -> Result<String> {
    let dir = tempfile::tempdir()?;
    let a = node(dir.path(), "node-a").await?;
    let b = node(dir.path(), "node-b").await?;
    let mut urls = Vec::new();
    for state in [&a, &b] {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        urls.push(format!("http://{}", listener.local_addr()?));
        let router = vigil_web::create_router((*state).clone());
        tokio::spawn(async move { axum::serve(listener, router).await.ok() });
    }
    let interval = Duration::from_millis(100);
    let ha = vigil_web::spawn_mesh_announcer(a.clone(), vec![urls[1].clone()], interval);
    let hb = vigil_web::spawn_mesh_announcer(b.clone(), vec![urls[0].clone()], interval);
    let started = Instant::now();
    let mut converged = false;
    while started.elapsed() < Duration::from_secs(5) {
        if a.gossip.remote_peer_count().await == 1 && b.gossip.remote_peer_count().await == 1 {
            converged = true;
            break;
        }
        tokio::time::sleep(Duration::from_millis(25)).await;
    }
    ha.abort();
    hb.abort();
    if !converged {
        return Err(anyhow!("nodes did not discover each other within 5s"));
    }
    Ok(format!(
        "both nodes listed each other after {} ms",
        started.elapsed().as_millis()
    ))
}
