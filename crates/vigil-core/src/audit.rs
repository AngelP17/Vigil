use crate::copilot::{CopilotRequest, CopilotResponse};
use crate::merkle::{build_merkle_proof, compute_merkle_root};
use crate::models::{DecisionAuditLog, OperatorAction};
use serde_json::{json, Value};
use sqlx::SqlitePool;
use uuid::Uuid;

fn timeline_hashes(snapshot: &Value) -> Vec<String> {
    snapshot
        .get("timeline")
        .and_then(Value::as_array)
        .map(|timeline| {
            timeline
                .iter()
                .map(|item| compute_merkle_root(&[item.to_string()]))
                .collect()
        })
        .unwrap_or_default()
}

pub const VERIFIED: &str = "Valid Merkle path - data untampered";
pub const VERIFICATION_FAILED: &str = "Merkle verification failed";
pub const NOTHING_TO_VERIFY: &str = "No audit records to verify";

/// Root of a detection entry: everything a replay shows for it.
fn detection_root(snapshot_json: &str, rule_id: &str, reasoning: &str) -> String {
    compute_merkle_root(&detection_leaves(snapshot_json, rule_id, reasoning))
}

fn detection_leaves(snapshot_json: &str, rule_id: &str, reasoning: &str) -> Vec<String> {
    vec![
        snapshot_json.to_string(),
        rule_id.to_string(),
        reasoning.to_string(),
    ]
}

/// The hashes that lead to a detection's stored root, ending with the root itself
/// when the entry is intact. An entry from an earlier version gets its timeline's.
fn detection_proof(audit: &DecisionAuditLog) -> Vec<String> {
    let snapshot_json = audit.inputs_snapshot_json.as_deref().unwrap_or_default();
    if audit.merkle_root.is_some() && audit.merkle_root == timeline_only_root(audit) {
        let snapshot = serde_json::from_str::<Value>(snapshot_json).unwrap_or_default();
        let leaves = timeline_hashes(&snapshot);
        return build_merkle_proof(&if leaves.is_empty() {
            vec![snapshot_json.to_string()]
        } else {
            leaves
        });
    }
    build_merkle_proof(&detection_leaves(
        snapshot_json,
        audit.rule_id.as_deref().unwrap_or_default(),
        audit.reasoning_text.as_deref().unwrap_or_default(),
    ))
}

/// Recomputes the Merkle root an audit entry was stored with, using the same
/// inputs `log_decision` and `log_copilot_response` hashed at write time.
pub fn expected_root(audit: &DecisionAuditLog) -> Option<String> {
    let snapshot_json = audit.inputs_snapshot_json.as_deref()?;
    let text = audit.reasoning_text.as_deref().unwrap_or_default();
    if audit.stage.as_deref() == Some("copilot") {
        return Some(compute_merkle_root(&[
            snapshot_json.to_string(),
            text.to_string(),
        ]));
    }
    Some(detection_root(
        snapshot_json,
        audit.rule_id.as_deref()?,
        text,
    ))
}

/// Earlier versions hashed only a detection's timeline. Their entries can still be
/// checked that far. A newer entry never passes here, because its stored root was
/// built from different leaves.
fn timeline_only_root(audit: &DecisionAuditLog) -> Option<String> {
    if audit.stage.as_deref() == Some("copilot") {
        return None;
    }
    let snapshot_json = audit.inputs_snapshot_json.as_deref()?;
    let snapshot = serde_json::from_str::<Value>(snapshot_json).ok()?;
    let leaves = timeline_hashes(&snapshot);
    Some(if leaves.is_empty() {
        compute_merkle_root(&[snapshot_json.to_string()])
    } else {
        compute_merkle_root(&leaves)
    })
}

fn audit_verifies(audit: &DecisionAuditLog) -> bool {
    audit.merkle_root.is_some()
        && (audit.merkle_root == expected_root(audit)
            || audit.merkle_root == timeline_only_root(audit))
}

pub async fn log_decision(
    pool: &SqlitePool,
    incident_id: &str,
    snapshot: Value,
    rule_id: &str,
    reasoning: &str,
) -> sqlx::Result<()> {
    let snapshot_json = snapshot.to_string();
    let merkle_root = detection_root(&snapshot_json, rule_id, reasoning);

    sqlx::query(
        "INSERT INTO decision_audit_log
        (id, incident_id, stage, rule_id, rule_version, inputs_snapshot_json, reasoning_text, merkle_root, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(incident_id)
    .bind("detect")
    .bind(rule_id)
    .bind("v1")
    .bind(snapshot_json)
    .bind(reasoning)
    .bind(merkle_root)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn log_copilot_response(
    pool: &SqlitePool,
    incident_id: &str,
    request: &CopilotRequest,
    response: &CopilotResponse,
    snapshot: Value,
) -> sqlx::Result<()> {
    let snapshot_json = snapshot.to_string();
    let merkle_root = compute_merkle_root(&[snapshot_json.clone(), response.answer.clone()]);

    sqlx::query(
        "INSERT INTO decision_audit_log
        (id, incident_id, stage, rule_id, rule_version, inputs_snapshot_json, reasoning_text, merkle_root, created_at)
        VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
    )
    .bind(Uuid::new_v4().to_string())
    .bind(incident_id)
    .bind("copilot")
    .bind(request.mode.as_str())
    .bind(&response.prompt_version)
    .bind(snapshot_json)
    .bind(&response.answer)
    .bind(merkle_root)
    .bind(chrono::Utc::now().to_rfc3339())
    .execute(pool)
    .await?;

    Ok(())
}

pub async fn get_replay(pool: &SqlitePool, incident_id: &str) -> sqlx::Result<Value> {
    let audits = sqlx::query_as::<_, DecisionAuditLog>(
        "SELECT id, incident_id, stage, rule_id, rule_version, inputs_snapshot_json, reasoning_text, merkle_root, created_at
         FROM decision_audit_log WHERE incident_id = ?1 ORDER BY datetime(created_at) ASC",
    )
    .bind(incident_id)
    .fetch_all(pool)
    .await?;

    let actions = sqlx::query_as::<_, OperatorAction>(
        "SELECT id, incident_id, action_type, action_note, taken_by, taken_at
         FROM operator_actions WHERE incident_id = ?1 ORDER BY datetime(taken_at) ASC",
    )
    .bind(incident_id)
    .fetch_all(pool)
    .await?;

    let mut timeline = Vec::new();
    let mut rules_fired = Vec::new();
    let mut reasoning = Vec::new();
    let mut root = String::new();
    let mut proof = Vec::new();
    let mut copilot_entries = Vec::new();

    for audit in &audits {
        if audit.stage.as_deref() == Some("copilot") {
            let snapshot = audit
                .inputs_snapshot_json
                .as_deref()
                .and_then(|raw| serde_json::from_str::<Value>(raw).ok())
                .unwrap_or_else(|| json!({}));

            copilot_entries.push(json!({
                "id": audit.id,
                "mode": snapshot.get("mode").cloned().unwrap_or_else(|| json!(audit.rule_id.clone().unwrap_or_else(|| "ask".to_string()))),
                "question": snapshot.get("question").cloned().unwrap_or(Value::Null),
                "requested_by": snapshot.get("requested_by").cloned().unwrap_or(Value::Null),
                "headline": snapshot.get("headline").cloned().unwrap_or(Value::Null),
                "confidence": snapshot.get("confidence").cloned().unwrap_or(Value::Null),
                "guardrail": snapshot.get("guardrail").cloned().unwrap_or(Value::Null),
                "tools_used": snapshot.get("tools_used").cloned().unwrap_or_else(|| json!([])),
                "citations": snapshot.get("citations").cloned().unwrap_or_else(|| json!([])),
                "answer": audit.reasoning_text,
                "merkle_root": audit.merkle_root,
                "created_at": audit.created_at,
            }));
            continue;
        }

        if let Some(snapshot_json) = &audit.inputs_snapshot_json {
            if let Ok(snapshot) = serde_json::from_str::<Value>(snapshot_json) {
                if let Some(items) = snapshot.get("timeline").and_then(Value::as_array) {
                    timeline.extend(items.iter().cloned());
                }
            }
        }

        if let Some(rule_id) = &audit.rule_id {
            rules_fired.push(rule_id.clone());
        }
        if let Some(reason) = &audit.reasoning_text {
            reasoning.push(reason.clone());
        }
        if let Some(merkle_root) = &audit.merkle_root {
            root = merkle_root.clone();
            proof = detection_proof(audit);
        }
    }

    let failed_entries: Vec<&str> = audits
        .iter()
        .filter(|audit| !audit_verifies(audit))
        .map(|audit| audit.id.as_str())
        .collect();
    let verification = if audits.is_empty() {
        NOTHING_TO_VERIFY
    } else if failed_entries.is_empty() {
        VERIFIED
    } else {
        VERIFICATION_FAILED
    };

    Ok(json!({
        "incident_id": incident_id,
        "timeline": timeline,
        "rules_fired": rules_fired,
        "reasoning": reasoning.join(" | "),
        "merkle_root": root,
        "proof": proof,
        "operator_actions": actions,
        "copilot_entries": copilot_entries,
        "verification": verification,
        "verified_entries": audits.len() - failed_entries.len(),
        "failed_entries": failed_entries,
    }))
}
