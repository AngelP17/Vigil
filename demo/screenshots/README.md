# Dashboard screenshots

The scripts in this folder capture the running dashboard. Run the steps below to retake the images.

| File | View |
|------|------|
| `replay-view.png` | Replay & audit after “View Replay & Audit Trail” |
| `incident-list.png` | Incidents (default) |
| `incident-detail.png` | First incident detail |
| `health-card.png` | System Health |
| `sensor-trends.png` | Sensor trends (Chart.js) |
| `mesh-topology.png` | Mesh (`capture-all.mjs` only) |
| `../../docs/readme-vigil-landing.png` | Landing page `/` (`capture-landing.mjs` or `capture-all.mjs`) |

## Regenerate

1. Start the API + UI (daemon seeds demo data on startup):

   ```bash
   cargo run -p vigil-cli -- daemon --port 8080
   ```

2. In another terminal:

   ```bash
   cd demo/screenshots
   npm install
   npx playwright install chromium
   VIGIL_BASE_URL=http://127.0.0.1:8080 node capture.mjs
   ```

3. Landing page image (`docs/readme-vigil-landing.png`):

   ```bash
   node capture-landing.mjs
   ```

Optional: set `VIGIL_BASE_URL` if the server uses another host/port.
