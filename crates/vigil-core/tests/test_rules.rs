use vigil_core::{rules::detect_incidents, DataNode};

fn node(sensor_id: &str, value: f64, ts: u64) -> DataNode {
    DataNode::new(sensor_id, value, ts, None)
}

#[test]
fn detects_v1_incident_patterns() {
    let events = vec![
        node("north-line1-temp", 72.0, 1),
        node("north-line1-temp", 74.0, 2),
        node("north-line1-temp", 96.0, 3),
        node("central-line2-vibration", 1.0, 1),
        node("central-line2-vibration", 1.2, 2),
        node("central-line2-vibration", 8.8, 3),
        node("south-line3-temp", 98.0, 4),
        node("south-line3-vibration", 9.1, 5),
    ];

    let incidents = detect_incidents(&events);
    let types: Vec<_> = incidents
        .iter()
        .filter_map(|incident| incident.incident_type.clone())
        .collect();

    assert!(types.iter().any(|kind| kind == "temp_spike"));
    assert!(types.iter().any(|kind| kind == "vibration_anomaly"));
}

const MINUTE_NS: u64 = 60 * 1_000_000_000;

fn hot_machines(gap_ns: u64) -> Vec<DataNode> {
    [
        "plant-a-line1-temp",
        "plant-b-line2-temp",
        "plant-c-line3-temp",
    ]
    .iter()
    .enumerate()
    .map(|(i, sensor)| node(sensor, 98.0, 1_700_000_000_000_000_000 + i as u64 * gap_ns))
    .collect()
}

fn cascades(events: &[DataNode]) -> usize {
    detect_incidents(events)
        .iter()
        .filter(|incident| incident.incident_type.as_deref() == Some("multi_machine_cascade"))
        .count()
}

#[test]
fn cascade_needs_three_machines_inside_five_minutes_of_telemetry_time() {
    assert_eq!(cascades(&hot_machines(2 * MINUTE_NS)), 1);
}

#[test]
fn failures_hours_apart_are_not_a_cascade() {
    assert_eq!(cascades(&hot_machines(60 * MINUTE_NS)), 0);
}
