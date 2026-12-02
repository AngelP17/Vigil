/**
 * Capture ALL dashboard views with populated content.
 */
import { chromium } from 'playwright';
import { dirname, join } from 'path';
import { fileURLToPath } from 'url';

const __dirname = dirname(fileURLToPath(import.meta.url));
const base = process.env.VIGIL_BASE_URL || 'http://127.0.0.1:8080';

async function shot(page, name) {
  if (await page.getByTestId('sample-data-banner').count()) {
    throw new Error(`Refusing to capture ${name}: the page is showing sample data, not the live backend.`);
  }
  await page.screenshot({
    path: join(__dirname, name),
    fullPage: false,
  });
}

async function main() {
  const browser = await chromium.launch(process.env.PLAYWRIGHT_CHANNEL ? { channel: process.env.PLAYWRIGHT_CHANNEL } : {});
  const page = await browser.newPage({
    viewport: { width: 1440, height: 900 },
  });

  // Landing page
  await page.goto(`${base}/`, { waitUntil: 'networkidle', timeout: 60000 });
  await page.waitForTimeout(2500);
  await shot(page, '../../docs/readme-vigil-landing.png');

  // Dashboard - Incidents
  await page.goto(`${base}/dashboard#incidents`, {
    waitUntil: 'networkidle',
    timeout: 60000,
  });
  await page.waitForTimeout(2500);
  await shot(page, 'incident-list.png');

  // Incident Detail: use a real incident id from the running backend
  const incidents = await (await fetch(`${base}/api/incidents`)).json();
  if (!Array.isArray(incidents) || incidents.length === 0) {
    throw new Error('No incidents returned by the backend; run detection before capturing.');
  }
  await page.goto(`${base}/dashboard#detail/${incidents[0].id}`, {
    waitUntil: 'networkidle',
    timeout: 60000,
  });
  await page.waitForTimeout(2500);
  await shot(page, 'incident-detail.png');

  // Health
  await page.goto(`${base}/dashboard#health`, {
    waitUntil: 'networkidle',
    timeout: 60000,
  });
  await page.waitForTimeout(2000);
  await shot(page, 'health-card.png');

  // Telemetry
  await page.goto(`${base}/dashboard#telemetry`, {
    waitUntil: 'networkidle',
    timeout: 60000,
  });
  await page.waitForTimeout(2500);
  await shot(page, 'sensor-trends.png');

  // Mesh
  await page.goto(`${base}/dashboard#mesh`, {
    waitUntil: 'networkidle',
    timeout: 60000,
  });
  await page.waitForTimeout(1500);
  await shot(page, 'mesh-topology.png');

  await browser.close();
  console.log('All screenshots written to', __dirname);
}

main().catch((e) => {
  console.error(e);
  process.exit(1);
});
