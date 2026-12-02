import assert from 'node:assert/strict'
import { mkdir } from 'node:fs/promises'
import { join } from 'node:path'
import { chromium } from 'playwright'

const base = process.env.VIGIL_BASE_URL || 'http://127.0.0.1:8080'
const output = process.env.VIGIL_SCREENSHOTS || 'artifacts/workbench'
await mkdir(output, { recursive: true })
const browser = await chromium.launch({ channel: process.env.PLAYWRIGHT_CHANNEL || undefined })
try {
  const page = await browser.newPage({ viewport: { width: 1440, height: 900 } })
  const errors = []
  page.on('pageerror', error => errors.push(error.message))
  await page.goto(new URL('/dashboard', base).href)
  await page.getByText('Demo environment.', { exact: false }).waitFor()
  const incidentsResponse = await page.request.get(new URL('/api/incidents', base).href)
  assert.ok(incidentsResponse.ok())
  const incidents = await incidentsResponse.json()
  assert.ok(incidents.length > 0)

  await page.goto(new URL('/dashboard#detail/' + encodeURIComponent(incidents[0].id), base).href)
  await page.getByRole('heading', { name: incidents[0].title, exact: true }).first().waitFor()
  await page.screenshot({ path: join(output, 'seeded-incident.png') })

  await page.goto(new URL('/dashboard#detail/missing-proof-incident', base).href)
  await page.getByText('Incident not found.', { exact: true }).waitFor()
  await page.getByLabel('Username', { exact: true }).fill('missing-proof-user')
  await page.getByLabel('Password', { exact: true }).fill('invalid-demo-input')
  await page.getByRole('button', { name: 'Sign in', exact: true }).click()
  await page.getByRole('alert').filter({ hasText: 'Invalid username or password.' }).waitFor()
  assert.equal(await page.evaluate(() => sessionStorage.getItem('vigil_token')), null)
  await page.screenshot({ path: join(output, 'error-states.png') })

  await page.goto(new URL('/missing-proof-page', base).href)
  await page.getByRole('heading', { name: 'Page not found' }).waitFor()
  assert.deepEqual(errors, [])
} finally {
  await browser.close()
}
