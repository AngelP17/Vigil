import assert from 'node:assert/strict';
import { beforeEach, test } from 'node:test';
import * as api from '../src/lib/api.ts';
import { replayVerdict } from '../src/lib/replay.ts';

const page = globalThis as Record<string, unknown>;
let downloads: string[] = [];

beforeEach(() => {
  downloads = [];
  page.sessionStorage = { getItem: () => null };
  page.window = { dispatchEvent: () => true };
  page.document = {
    createElement: () => ({ click() { downloads.push((this as { download?: string }).download ?? ''); } }),
  };
  page.fetch = async () => { throw new TypeError('connection refused'); };
});

test('only the verified verdict counts as verified', () => {
  assert.equal(replayVerdict({ verification: 'Valid Merkle path - data untampered' }).verified, true);
  for (const verification of ['Merkle verification failed', 'No audit records to verify', '', undefined, null, true]) {
    assert.equal(replayVerdict({ verification }).verified, false, String(verification));
  }
});

test('an unreachable backend never yields a replay verdict or an analysis', async () => {
  await assert.rejects(api.getReplay('inc-1'), /Backend unreachable/);
  await assert.rejects(api.runCopilot('inc-1', 'summary'), /Backend unreachable/);
});

test('an unreachable backend never yields an export file', async () => {
  for (const run of [() => api.exportCsv(), () => api.exportIncidentJson('inc-1'), () => api.exportIncidentPdf('inc-1')]) {
    await assert.rejects(run, /Nothing was exported/);
  }
  assert.deepEqual(downloads, []);
});
