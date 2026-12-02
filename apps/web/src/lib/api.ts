/**
 * Vigil API Client
 * Handles all communication with the Axum backend.
 * When the backend is unreachable, read calls return labeled sample data and
 * announce it through the `vigil:sample-data` event so the UI can say so.
 * HTTP errors are never masked, and write calls never pretend to succeed.
 */

const API_BASE = '';

function getToken(): string {
  return sessionStorage.getItem('vigil_token') || '';
}

export class BackendUnreachableError extends Error {
  constructor(cause: unknown) {
    super('Vigil backend is unreachable');
    this.name = 'BackendUnreachableError';
    this.cause = cause;
  }
}

const sampleSources = new Set<string>();

export function getSampleSources(): string[] {
  return [...sampleSources];
}

/** Rethrows anything except an unreachable backend, then records that `source` is showing sample data. */
function fallbackToSample(error: unknown, source: string): void {
  if (!(error instanceof BackendUnreachableError)) throw error;
  sampleSources.add(source);
  window.dispatchEvent(new CustomEvent('vigil:sample-data', { detail: getSampleSources() }));
}

function toUserFacingError(error: unknown): Error {
  if (error instanceof BackendUnreachableError) return new Error('Backend unreachable. Nothing was saved.');
  return error instanceof Error ? error : new Error(String(error));
}

async function apiFetch(path: string, opts: RequestInit = {}): Promise<Response> {
  const headers = new Headers(opts.headers || {});
  const token = getToken();
  if (token) headers.set('Authorization', `Bearer ${token}`);
  if (!headers.has('Content-Type') && opts.body && typeof opts.body === 'string') {
    headers.set('Content-Type', 'application/json');
  }
  try {
    return await fetch(`${API_BASE}${path}`, { ...opts, headers });
  } catch (error) {
    throw new BackendUnreachableError(error);
  }
}

/* ─── AUTH ─── */

export async function login(username: string, password: string) {
  try {
    const res = await apiFetch('/api/auth/login', {
      method: 'POST',
      body: JSON.stringify({ username, password }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const data = await res.json();
    sessionStorage.setItem('vigil_token', data.token);
    return data;
  } catch (error) {
    fallbackToSample(error, 'login');
    // Mock fallback
    const mock = { token: 'mock-token-xyz', username, role: 'supervisor', tenant_id: 'default' };
    sessionStorage.setItem('vigil_token', mock.token);
    return mock;
  }
}

export async function logout() {
  const token = getToken();
  if (token && !token.startsWith('mock')) {
    await apiFetch('/api/auth/logout', {
      method: 'POST',
      body: JSON.stringify({ token }),
    });
  }
  sessionStorage.removeItem('vigil_token');
}

export async function getMe() {
  try {
    const res = await apiFetch('/api/auth/me');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getMe');
    return { username: 'operator', role: 'supervisor', tenant_id: 'default' };
  }
}

/* ─── HEALTH ─── */

export async function getHealth() {
  try {
    const res = await apiFetch('/api/health');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getHealth');
    return {
      events_last_hour: 1247,
      incidents_open: 3,
      data_quality: '97%',
      mesh_nodes: 4,
      invalid_events: 12,
      last_ingest: new Date().toISOString(),
    };
  }
}

export async function getStatus() {
  try {
    const res = await apiFetch('/api/status');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getStatus');
    return {
      node_id: 'vigil-node-01',
      stats: { total_records: 45231 },
      uptime_seconds: 86400,
    };
  }
}

/* ─── INCIDENTS ─── */

export interface Incident {
  id: string;
  title?: string;
  description?: string;
  recommended_action?: string;
  severity: string;
  status: string;
  machine_id?: string;
  incident_type?: string;
  opened_at?: string;
  closed_at?: string | null;
  tenant_id?: string;
  sla_ack_by?: string;
  rank?: number;
}

export interface MaintenanceTicket {
  ticket_type?: string;
  machine_id?: string;
  description?: string;
  status?: string;
  opened_at?: string;
}

export interface IncidentDetail {
  incident: Incident;
  actions: ActionRecord[];
  timeline?: TimelineEvent[];
  copilot_history?: CopilotRecord[];
  maintenance_tickets?: MaintenanceTicket[];
}


/** GET /api/incidents/:id returns `note`/`created_at`; the POST action response returns `action_note`/`taken_at`. */
export interface ActionRecord {
  id: string;
  action_type: string;
  note?: string | null;
  action_note?: string | null;
  taken_by?: string | null;
  created_at?: string | null;
  taken_at?: string | null;
}

export interface TimelineEvent {
  timestamp: string;
  event_type: string;
  description: string;
  actor?: string;
}

export interface CopilotRecord {
  mode: string;
  response: string;
  requested_by: string;
  created_at: string;
}

const MOCK_INCIDENTS: Incident[] = [
  {
    id: 'inc-001',
    title: 'Temperature Spike on Ontario Line 1',
    description: 'Temperature sensor ontario-line1-temp exceeded rolling baseline by 18% over a 5-minute window. Correlated with maintenance ticket MT-2024-0892 (scheduled bearing inspection).',
    severity: 'critical',
    status: 'open',
    machine_id: 'ontario-line1',
    incident_type: 'temp_spike',
    opened_at: new Date(Date.now() - 1000 * 60 * 12).toISOString(),
    tenant_id: 'default',
  },
  {
    id: 'inc-002',
    title: 'Vibration Anomaly - Detroit Press',
    description: 'Vibration RMS exceeded threshold band (baseline +2.3 sigma). Peak frequency at 118 Hz suggests possible bearing cage defect.',
    severity: 'high',
    status: 'acknowledged',
    machine_id: 'detroit-press',
    incident_type: 'vibration_anomaly',
    opened_at: new Date(Date.now() - 1000 * 60 * 45).toISOString(),
    tenant_id: 'default',
  },
  {
    id: 'inc-003',
    title: 'Multi-Machine Cascade Risk',
    description: 'Correlated temperature deviations across ontario-line1 and ontario-line2 within a 3-minute window. Cascade pattern detected with 78% confidence.',
    severity: 'medium',
    status: 'assigned',
    machine_id: 'ontario-line1,ontario-line2',
    incident_type: 'multi_machine_cascade',
    opened_at: new Date(Date.now() - 1000 * 60 * 90).toISOString(),
    tenant_id: 'default',
  },
  {
    id: 'inc-004',
    title: 'Temperature Spike - Georgia Line 2',
    description: 'Sample data: temperature exceeded the rolling baseline on Georgia Line 2.',
    severity: 'high',
    status: 'open',
    machine_id: 'georgia-line2',
    incident_type: 'temp_spike',
    opened_at: new Date(Date.now() - 1000 * 60 * 180).toISOString(),
    tenant_id: 'default',
  },
];

export async function listIncidents(filters?: Record<string, string>) {
  try {
    const qs = filters ? '?' + new URLSearchParams(filters).toString() : '';
    const res = await apiFetch('/api/incidents' + qs);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'listIncidents');
    return MOCK_INCIDENTS;
  }
}

export async function getIncident(id: string): Promise<IncidentDetail> {
  try {
    const res = await apiFetch(`/api/incidents/${id}`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getIncident');
    const inc = MOCK_INCIDENTS.find(i => i.id === id) || MOCK_INCIDENTS[0];
    return {
      incident: inc,
      actions: [
        { id: 'act-1', action_type: 'acknowledge', action_note: 'Acknowledged by shift supervisor', taken_by: 'operator_1', taken_at: new Date(Date.now() - 1000 * 60 * 30).toISOString() },
        { id: 'act-2', action_type: 'assign_maintenance', action_note: 'Assigned to maintenance team B', taken_by: 'supervisor_jones', taken_at: new Date(Date.now() - 1000 * 60 * 25).toISOString() },
      ],
      timeline: [
        { timestamp: inc.opened_at || '', event_type: 'detection', description: `Rule ${inc.incident_type} fired`, actor: 'vigil-engine' },
        { timestamp: new Date(Date.now() - 1000 * 60 * 30).toISOString(), event_type: 'action', description: 'Incident acknowledged', actor: 'operator_1' },
        { timestamp: new Date(Date.now() - 1000 * 60 * 25).toISOString(), event_type: 'action', description: 'Assigned to maintenance team B', actor: 'supervisor_jones' },
      ],
      copilot_history: [
        { mode: 'summary', response: 'This incident indicates a significant temperature excursion on Ontario Line 1. The spike correlates with scheduled maintenance (MT-2024-0892) but exceeds expected variance. Recommend immediate inspection of cooling subsystem.', requested_by: 'operator_1', created_at: new Date(Date.now() - 1000 * 60 * 28).toISOString() },
      ],
    };
  }
}

export async function takeAction(incidentId: string, actionType: string, note: string, takenBy: string) {
  try {
    const res = await apiFetch(`/api/incidents/${incidentId}/actions`, {
      method: 'POST',
      body: JSON.stringify({ action_type: actionType, note, taken_by: takenBy }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    throw toUserFacingError(error);
  }
}

export async function runDetection() {
  try {
    const res = await apiFetch('/api/detection/run', { method: 'POST' });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    throw toUserFacingError(error);
  }
}

/* ─── REPLAY ─── */

export async function getReplay(id: string) {
  try {
    const res = await apiFetch(`/api/incidents/${id}/replay`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getReplay');
    return {
      incident_id: id,
      merkle_root: '0x7a3f9c2e8b1d4f6a0e5c3b9d7f2a8e1c4b6d0f3a9e7c2b5d8f1a4e6c3b9d7f2a',
      proof: [
        '0x3b9d7f2a8e1c4b6d0f3a9e7c2b5d8f1a4e6c3b9d7f2a7a3f9c2e8b1d4f6a0e5c',
        '0x8e1c4b6d0f3a9e7c2b5d8f1a4e6c3b9d7f2a7a3f9c2e8b1d4f6a0e5c3b9d7f2a',
      ],
      verification: 'Valid Merkle path - data untampered',
      timeline: [
        { ts: new Date(Date.now() - 1000 * 60 * 15).toISOString(), event: 'telemetry_ingest', hash: '0xabc123' },
        { ts: new Date(Date.now() - 1000 * 60 * 14).toISOString(), event: 'rule_evaluation', hash: '0xdef456' },
        { ts: new Date(Date.now() - 1000 * 60 * 12).toISOString(), event: 'incident_created', hash: '0xghi789' },
      ],
    };
  }
}

/* ─── COPILOT ─── */

export async function runCopilot(id: string, mode: string, question?: string) {
  try {
    const res = await apiFetch(`/api/incidents/${id}/copilot`, {
      method: 'POST',
      body: JSON.stringify({ mode, question, requested_by: 'operator' }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'runCopilot');
    const responses: Record<string, string> = {
      summary: 'This incident indicates a temperature excursion beyond the rolling baseline on Ontario Line 1. The deviation is 18% over 5 minutes, correlated with maintenance ticket MT-2024-0892. Confidence: 94%.',
      explain: 'The temp_spike rule fired because the rolling 5-minute average exceeded the baseline by >15%. Contributing factors: ambient temperature (+2C), reduced coolant flow (detected in auxiliary sensor), and bearing friction increase.',
      handoff: 'SHIFT HANDOFF: Ontario Line 1 temp spike (inc-001). Maintenance ticket MT-2024-0892 is relevant. Team B assigned. Next action: inspect cooling subsystem. Estimated resolution: 45 minutes.',
      qa: question || 'No question provided.',
    };
    return { mode, response: responses[mode] || responses.summary };
  }
}

/* ─── SENSORS ─── */

export async function listSensors() {
  try {
    const res = await apiFetch('/api/sensors');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'listSensors');
    return [
      'ontario-line1-temp',
      'ontario-line1-vibration',
      'ontario-line2-temp',
      'detroit-press-temp',
      'detroit-press-vibration',
    ];
  }
}

export interface DataPoint {
  x: string;
  y: number;
}

export async function getSensorHistory(sensorId: string) {
  try {
    const res = await apiFetch(`/api/sensor/${encodeURIComponent(sensorId)}/history`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getSensorHistory');
    // Generate realistic mock time-series data
    const points: DataPoint[] = [];
    const now = Date.now();
    const base = sensorId.includes('temp') ? 68 : 2.3;
    const variance = sensorId.includes('temp') ? 8 : 1.2;
    for (let i = 60; i >= 0; i--) {
      const t = now - i * 60000;
      const noise = (Math.random() - 0.5) * variance;
      const trend = sensorId.includes('temp') && i < 15 ? 12 : 0;
      points.push({
        x: new Date(t).toISOString(),
        y: Number((base + noise + trend).toFixed(2)),
      });
    }
    return { datapoints: points };
  }
}

export async function getSensorAnalytics(sensorId: string) {
  try {
    const res = await apiFetch(`/api/sensor/${encodeURIComponent(sensorId)}/analytics`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getSensorAnalytics');
    return {
      sensor: sensorId,
      stats: { mean: 71.4, std_dev: 3.2, min: 62.1, max: 89.3, count: 4821 },
      trend: 'increasing',
    };
  }
}

export async function simulateSensor(sensorId: string) {
  try {
    const res = await apiFetch(`/api/sensor/${encodeURIComponent(sensorId)}/simulate?count=8`, { method: 'POST' });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    throw toUserFacingError(error);
  }
}

export async function writeSensor(sensorId: string, value: number) {
  try {
    const res = await apiFetch(`/api/sensor/${encodeURIComponent(sensorId)}/write`, {
      method: 'POST',
      headers: { 'Content-Type': 'text/plain' },
      body: String(value),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    throw toUserFacingError(error);
  }
}

/* ─── MESH ─── */

export async function getMeshTopology() {
  try {
    const res = await apiFetch('/api/mesh/topology');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getMeshTopology');
    return {
      local_node: { id: 'vigil-node-01', address: '127.0.0.1:8080', last_seen: new Date().toISOString() },
      peers: [
        { id: 'vigil-node-02', address: '192.168.1.42:8080', last_seen: new Date(Date.now() - 30000).toISOString(), status: 'healthy' },
        { id: 'vigil-node-03', address: '192.168.1.43:8080', last_seen: new Date(Date.now() - 120000).toISOString(), status: 'degraded' },
      ],
    };
  }
}

/* ─── EXPORTS ─── */

export async function exportCsv(filters?: Record<string, string>) {
  try {
    const qs = filters ? '?' + new URLSearchParams(filters).toString() : '';
    const res = await apiFetch('/api/incidents/export/csv' + qs);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const blob = await res.blob();
    downloadBlob(blob, 'vigil-incidents.csv');
  } catch (error) {
    fallbackToSample(error, 'exportCsv');
    const csv = 'id,title,severity,status,machine_id,opened_at\n' +
      MOCK_INCIDENTS.map(i => `${i.id},${i.title},${i.severity},${i.status},${i.machine_id || ''},${i.opened_at}`).join('\n');
    downloadBlob(new Blob([csv], { type: 'text/csv' }), 'vigil-incidents.csv');
  }
}

export async function exportIncidentJson(id: string) {
  try {
    const res = await apiFetch(`/api/incidents/${id}/export/json`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const blob = await res.blob();
    downloadBlob(blob, `incident-${id}.json`);
  } catch (error) {
    fallbackToSample(error, 'exportIncidentJson');
    const detail = await getIncident(id);
    const blob = new Blob([JSON.stringify(detail, null, 2)], { type: 'application/json' });
    downloadBlob(blob, `incident-${id}.json`);
  }
}

export async function exportIncidentPdf(id: string) {
  try {
    const res = await apiFetch(`/api/incidents/${id}/export/pdf`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    const blob = await res.blob();
    downloadBlob(blob, `incident-${id}.pdf`);
  } catch (error) {
    fallbackToSample(error, 'exportIncidentPdf');
    alert('PDF export requires backend PDF generation. Using JSON fallback.');
    await exportIncidentJson(id);
  }
}

function downloadBlob(blob: Blob, filename: string) {
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  a.click();
  URL.revokeObjectURL(url);
}

/* ─── SLACK ─── */

export async function getSlackStatus() {
  try {
    const res = await apiFetch('/api/integrations/slack');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getSlackStatus');
    return { configured: false };
  }
}

export async function saveSlackWebhook(url: string) {
  try {
    const res = await apiFetch('/api/integrations/slack', {
      method: 'PUT',
      body: JSON.stringify({ webhook_url: url || null }),
    });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    throw toUserFacingError(error);
  }
}

export async function testSlackWebhook() {
  try {
    const res = await apiFetch('/api/integrations/slack/test', { method: 'POST', body: '{}' });
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    throw toUserFacingError(error);
  }
}

/* ─── LINE OEE ─── */

export async function getLineOee(lineId: string) {
  try {
    const res = await apiFetch(`/api/line/${encodeURIComponent(lineId)}/oee`);
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getLineOee');
    // Offline fallback data
    return {
      line: lineId,
      metrics: { availability: 94.2, performance: 87.5, quality: 99.1, oee: 81.8 },
    };
  }
}

/* ─── DASHBOARD SUMMARY AGGREGATE ─── */

export interface DashboardSummary {
  incidents: Incident[];
  counts: {
    total: number;
    open: number;
    acknowledged: number;
    resolved: number;
  };
  health: {
    last_ingest: string | null;
    events_last_hour: number;
    incidents_open: number;
    invalid_events: number;
    mesh_nodes: number;
    data_quality: string;
  };
  slack: {
    configured: boolean;
    masked_url?: string;
  };
  node_id: string;
}

export async function getDashboardSummary(): Promise<DashboardSummary> {
  try {
    const res = await apiFetch('/api/dashboard/summary');
    if (!res.ok) throw new Error(`HTTP ${res.status}`);
    return await res.json();
  } catch (error) {
    fallbackToSample(error, 'getDashboardSummary');
    // Offline fallback data
    return {
      incidents: MOCK_INCIDENTS,
      counts: {
        total: MOCK_INCIDENTS.length,
        open: MOCK_INCIDENTS.filter(i => i.status === 'open').length,
        acknowledged: MOCK_INCIDENTS.filter(i => i.status === 'acknowledged').length,
        resolved: MOCK_INCIDENTS.filter(i => i.status === 'resolved').length,
      },
      health: {
        last_ingest: new Date().toISOString(),
        events_last_hour: 1247,
        incidents_open: MOCK_INCIDENTS.filter(i => i.status === 'open').length,
        invalid_events: 12,
        mesh_nodes: 4,
        data_quality: '97%',
      },
      slack: {
        configured: false,
      },
      node_id: 'vigil-node-fallback',
    };
  }
}

