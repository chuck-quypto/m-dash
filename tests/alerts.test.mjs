import assert from 'node:assert/strict';
import { test } from 'node:test';
import { alertSentence, pacingSentence, windowAlert } from '../src/alerts.ts';

const reset = () => 'Sun';
const quota = { unit: 'percentage points', underuseHint: true, resetsAt: 1000,
  projectedRemainingPercent: 48, targetPerDay: 14.4, targetPerHour: 0.6, alert: null };

test('pacing names the unused allowance and both targets only for a healthy window', () => {
  assert.equal(pacingSentence(quota, reset), '~48% projected unused at the Sun reset. ~14.4%/day (~0.6%/hr) would use the rest.');
  for (const change of [{ underuseHint: false }, { resetsAt: null }, { alert: 'warning' }, { alert: 'critical' }, { alert: 'surge' }]) {
    assert.equal(pacingSentence({ ...quota, ...change }, reset), '');
  }
  assert.match(pacingSentence({ ...quota, unit: 'credits', underuseHint: false }, reset), /14.4 credits\/day/);
});

test('a low-allowance fallback describes the threshold selected in Settings', () => {
  const settings = { warningRemainingPercent: 30, criticalRemainingPercent: 10 };
  for (const [remaining, alert, threshold] of [[29, 'warning', 30], [9, 'critical', 10]]) {
    const facts = windowAlert('Codex', 'week', remaining, 1000, false, [], settings);
    assert.equal(facts.alert, alert);
    assert.equal(alertSentence(facts, reset), `Under ${threshold}% left.`);
  }
});
