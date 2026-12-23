# Vigil Agent

## Goal

Build a narrow, read-first incident copilot before any autonomous action loop.

This release stays intentionally bounded:

- summarize the selected incident
- explain why the incident fired
- prepare a shift handoff note
- answer bounded read-only questions from the incident, replay, and telemetry context

It does **not** change incident state, reroute work, assign maintenance, or write operator actions.

## Architecture

```mermaid
flowchart LR
    UI[Dashboard Copilot Panel] --> API[Axum Copilot Endpoints]
    API --> Tools[Read-only Tool Allowlist]
    Tools --> Incident[get_incident_detail]
    Tools --> Replay[get_replay]
    Tools --> Health[get_health_snapshot]
    Tools --> Telemetry[get_sensor_history]
    Tools --> Tickets[get_maintenance_context]
    API --> Engine[Read-first Copilot Engine]
    Engine --> Audit[decision_audit_log stage=copilot]
    Audit --> Replay
```

The current engine is deterministic and embedded. That keeps the feature usable offline and preserves a stable contract for a future external model provider.

## Tool List

- `get_incident_detail`
- `get_replay`
- `get_health_snapshot`
- `get_sensor_history`
- `get_maintenance_context`

The tool list is deliberately small. This copies the `open-swe` idea of a constrained tool surface without inheriting coding-agent privileges.

## Middleware Chain

1. Incident existence check
2. Mode validation
3. Read-only tool allowlist
4. Question sanitization and length check
5. Deterministic fact grounding against incident/replay/telemetry payloads
6. Audit persistence into `decision_audit_log`

## Approval Model

- `summary`, `explain`, `handoff`, `ask`: no approval required
- future action proposals: require operator approval
- future write tools: require explicit approval plus audit logging

The product should stay read-only until operator trust, audit visibility, and evaluation quality are strong enough for proposed actions.

## API Surface

- `GET /api/copilot/status`
- `POST /api/incidents/:id/copilot`

The copilot response shape is structured and includes:

- `headline`
- `answer`
- `confidence`
- `guardrail`
- `tools_used`
- `citations`
- `follow_ups`

## UI Changes

- new `Incident Copilot` panel in the incident detail column
- one-click modes for `summary`, `explain`, `handoff`, and `ask context`
- read-only question input
- copilot answers written back into replay under `Copilot Log`

## What To Reuse From open-swe

- tight tool allowlists
- middleware-based guardrails
- auditable workflow steps
- clear provider seams for future orchestration
- small, explicit system surfaces instead of unrestricted agent powers

## What To Ignore From open-swe

- shell access
- repo mutation and PR automation
- coding-agent task loops
- broad autonomous execution

Those are good patterns for engineering automation, not for plant operations.

## Not built

- An external model provider. The copilot fills fixed templates from the stored incident, replay and telemetry data, and reports itself as `embedded-read-only-v1`.
- Approval-gated action proposals. The copilot cannot change anything.
- Any evaluation of answer quality. The `confidence` value is a hand-written heuristic, not a measured probability.
