import { invoke, isTauri } from '@tauri-apps/api/core';
import { getVersion } from '@tauri-apps/api/app';
import { listen } from '@tauri-apps/api/event';
import './style.css';
import { updateView } from './update-view';
import { openMobileSync } from './mobile-sync';
import { breakdownPanels, emptyFilter, usageLogPage, type Breakdowns, type UsageFilter, type UsageList } from './usage-log';
import { awayUsagePanel, consistencyPage, ledgerCsv, remainingWorth, type AwayAccounts, type AwayReview, type Computers, type LedgerProvider, type Ledgers } from './consistency';
import { alertMark, alertSentence, defaultAlertThresholds, pacingSentence, timeLeftSentence, windowAlert, windowForecast, type Alert, type AlertReason, type AlertThresholds, type PaceFacts } from './alerts';
import brandMark from './brand/cnd-monogram-hybrid-transparent.png';

interface Allowance {
  id: string; label: string; remainingPercent: number; usedPercent: number;
  durationMins: number | null; resetsAt: number | null; blocked: boolean | null;
}
interface Snapshot {
  observedAt: number; plan: string | null; ordinaryUsageAllowed: boolean | null;
  windows: Allowance[];
  credits: { id: string; label: string; balance: string | null; unlimited: boolean }[];
  availableResets: number | null;
  resetDetails: { title: string | null; expiresAt: number | null }[];
  lifetimeTokens: number | null; peakDailyTokens: number | null;
  dailyUsage: { date: string; tokens: number }[];
  usageError: string | null;
}
interface Dashboard {
  settings: Settings; needsSetup: boolean;
  snapshot: Snapshot | null; error: string | null; refreshing: boolean;
  lastAttempt: number | null; nextRefresh: number | null;
  observations: number;
  grok: GrokSnapshot | null; grokError: string | null;
  claude: ClaudeSnapshot | null; claudeError: string | null; claudeUsageError: string | null; claudeEnabled: boolean;
  openrouter: OpenRouterSnapshot | null; openrouterError: string | null; openrouterConfigured: boolean;
  antigravity: AntigravitySnapshot | null; antigravityError: string | null;
  claudePing: { enabled: boolean; message: string; lastAttempt: number | null; lastTokens: number | null };
  forecasts: Forecast[];
  consistency: Ledgers;
  ledgerDays?: number;
  computers?: Computers;
  usageChannel?: boolean;
  usageRelayError: string | null;
}
interface Forecast extends PaceFacts {
  provider: string; label: string; unit: string; observedAt: number;
  perHour: number | null; exhaustsAt: number | null; resetsAt: number | null;
  resetBeforeExhaustion: boolean; sampleCount: number; sampleMinutes: number; reason: string | null;
  windowId: string | null; alert: Alert | null; alertReason: AlertReason | null; runsOutAt: number | null; surgeRatio: number | null;
  paceRunsOutAt: number | null; paceLastsToReset: boolean;
}
type Provider = 'codex' | 'claude' | 'grok' | 'openrouter' | 'antigravity';
type CompactWindow = 'codexFiveHour' | 'codexWeekly' | 'claudeFiveHour' | 'claudeWeekly' | 'grokAllowance' | 'antigravityGeminiFiveHour' | 'antigravityGeminiWeekly' | 'antigravityThirdPartyFiveHour' | 'antigravityThirdPartyWeekly';
interface Settings extends AlertThresholds {
  providers: Record<Provider, boolean>;
  compactWindows: CompactWindow[] | null;
  localLogs: boolean;
  underuseThresholdPercent: number;
  showUnderuseHints: boolean;
}
const providerNames: Record<Provider, string> = { codex: 'Codex', claude: 'Claude', grok: 'Grok', openrouter: 'OpenRouter', antigravity: 'Antigravity' };
const compactChoices: { id: CompactWindow; provider: Provider; label: string }[] = [
  { id: 'claudeFiveHour', provider: 'claude', label: 'Claude · five-hour' },
  { id: 'claudeWeekly', provider: 'claude', label: 'Claude · weekly' },
  { id: 'codexFiveHour', provider: 'codex', label: 'Codex · five-hour' },
  { id: 'codexWeekly', provider: 'codex', label: 'Codex · weekly' },
  { id: 'antigravityGeminiFiveHour', provider: 'antigravity', label: 'Antigravity · Gemini 5-hour' },
  { id: 'antigravityGeminiWeekly', provider: 'antigravity', label: 'Antigravity · Gemini weekly' },
  { id: 'antigravityThirdPartyFiveHour', provider: 'antigravity', label: 'Antigravity · Claude & GPT 5-hour' },
  { id: 'antigravityThirdPartyWeekly', provider: 'antigravity', label: 'Antigravity · Claude & GPT weekly' },
  { id: 'grokAllowance', provider: 'grok', label: 'Grok · included allowance' },
];
interface AntigravitySnapshot {
  observedAt: number; plan: string | null; windows: Allowance[];
  credits: { id: string; label: string; balance: string | null; unlimited: boolean }[];
  source: string;
  observedRequests?: number;
  observedTokens: number | null; observedSince: number | null; lastTokenAt: number | null;
  dailyUsage: { date: string; tokens: number }[];
}
interface OpenRouterSnapshot {
  observedAt: number; balanceUsd: number; totalCreditsUsd: number; totalUsageUsd: number;
  dailyUsage: { date: string; tokens: number }[]; usageError: string | null;
  importedTokens: number | null; historySince: string | null;
}
interface ClaudeSnapshot {
  observedAt: number; quotaObservedAt: number | null; windows: Allowance[];
  source: string;
  observedTokens: number | null; observedSince: number | null; lastTokenAt: number | null;
  dailyUsage: { date: string; tokens: number }[];
}
interface GrokSnapshot {
  observedAt: number; plan: string | null; remainingPercent: number | null;
  prepaidCents: number | null; onDemandCapCents: number | null; onDemandUsedCents: number | null;
  periodEnd: string | null;
}

const root = document.querySelector<HTMLDivElement>('#app')!;
let state: Dashboard = { settings: { providers: { codex: false, claude: false, grok: false, openrouter: false, antigravity: false }, compactWindows: null, localLogs: false, ...defaultAlertThresholds, underuseThresholdPercent: 35, showUnderuseHints: true }, needsSetup: false, snapshot: null, error: null, refreshing: false, lastAttempt: null, nextRefresh: null, observations: 0, grok: null, grokError: null, claude: null, claudeError: null, claudeUsageError: null, claudeEnabled: false, claudePing: { enabled: false, message: "Off. No automatic model requests.", lastAttempt: null, lastTokens: null }, openrouter: null, openrouterError: null, openrouterConfigured: false, antigravity: null, antigravityError: null, forecasts: [], consistency: {}, usageRelayError: null };
let page: 'overview' | 'history' | 'consistency' | 'usage' | 'connections' = 'overview';
const localDateTime = (epoch: number) => new Date(epoch - new Date(epoch).getTimezoneOffset() * 60_000).toISOString().slice(0, 16);
const away: AwayReview = { start: '', end: '', busy: false, error: '', result: null };
let awayOpened = false;

async function reviewAwayUsage() {
  const start = new Date(away.start).getTime() / 1000;
  const end = new Date(away.end).getTime() / 1000;
  away.result = null;
  away.error = '';
  if (!Number.isFinite(start) || !Number.isFinite(end) || start >= end || end > Date.now() / 1000) {
    away.error = 'Choose a start before the end, with both times at or before now.';
    render();
    return;
  }
  away.busy = true;
  render();
  try {
    const accounts = await invoke<AwayAccounts>('review_away_usage', { start, end });
    away.result = { start, end, accounts };
  } catch (error) {
    away.error = String(error);
  } finally {
    away.busy = false;
    if (page === 'consistency') render();
  }
}
let usageFilter: UsageFilter | null = null;
let usageList: UsageList | null | undefined;
let usageError: string | null = null;
let usageRequest = 0;
let breakdownDays = 7;
let breakdowns: Breakdowns | null = null;
let breakdownError: string | null = null;
let breakdownRequest = 0;

// `keep` leaves the current breakdowns on screen while a background refresh replaces them.
async function loadBreakdowns(keep = false) {
  const request = ++breakdownRequest;
  if (!keep) breakdowns = null;
  breakdownError = null;
  try {
    const data = await invoke<Breakdowns>('usage_breakdowns', { days: breakdownDays });
    if (request === breakdownRequest) breakdowns = data;
  } catch (error) { if (request === breakdownRequest) breakdownError = String(error); }
  if (request === breakdownRequest && page === 'usage') render('refresh');
}

function reloadUsage() {
  usageList = undefined;
  usageError = null;
  void loadUsage();
  void loadBreakdowns();
}
// After a refresh finishes, update the open Usage log without blanking it.
function refreshUsage() {
  void loadUsage();
  void loadBreakdowns(true);
}
const ledgerProviders = (): LedgerProvider[] => (['codex', 'claude', 'antigravity'] as const).filter(provider => state.settings.providers[provider]);
function currentUsageFilter() {
  const providers = ledgerProviders();
  if (!usageFilter || !providers.includes(usageFilter.provider)) usageFilter = emptyFilter(providers[0] ?? 'claude', state.ledgerDays || 28);
  return usageFilter;
}
async function loadUsage() {
  const filter = currentUsageFilter();
  const request = ++usageRequest;
  try {
    const { provider, ...rest } = filter;
    const list = await invoke<UsageList>('usage_list', { provider, filter: rest, csv: false });
    if (request === usageRequest) { usageList = list; usageError = null; }
  } catch (error) { if (request === usageRequest) { usageList = null; usageError = String(error); } }
  if (request === usageRequest && page === 'usage') render('refresh');
}
function showUsage(change: Partial<UsageFilter>) {
  if (page !== 'usage') void loadBreakdowns();
  usageFilter = { ...currentUsageFilter(), page: 0, ...change };
  usageList = undefined; usageError = null; page = 'usage'; render(); void loadUsage();
}
let historyProvider: 'codex' | 'claude' | 'antigravity' | 'openrouter' = 'codex';
let setupBusy = false;
// Results of Settings actions are shown beside the control that produced them and belong to
// the Settings page: leaving it clears them, so a confirmation never lingers on other pages.
type NoticeScope = 'preferences' | 'claudeFeed' | 'claudePing' | 'openrouter' | 'usageRelay' | 'ledger';
let notice: { scope: NoticeScope; text: string } | null = null;
const setNotice = (scope: NoticeScope, text: string) => { notice = text ? { scope, text } : null; };
const noticeLine = (scope: NoticeScope) => notice?.scope === scope ? `<p class="action-notice" role="status">${escape(notice.text)}</p>` : '';
let appError = '';
interface UsageRelay { endpoint: string; cloudSetup: string; code: string }
// undefined until first read; null when this computer has no usage channel.
let usageRelay: UsageRelay | null | undefined;
let usageRelayEndpoint = '';
let usageRelayLoading = false;
const collectorUnavailable = 'The local collector could not be reached. Restart m-dash and try again.';
let settingsDraft: Settings | null = null;
let started = false;
let appVersion = '';
const number = new Intl.NumberFormat(undefined, { maximumFractionDigits: 2 });
const compact = new Intl.NumberFormat(undefined, { notation: 'compact', maximumFractionDigits: 2 });
const usd = new Intl.NumberFormat(undefined, { style: 'currency', currency: 'USD' });
const escape = (value: unknown) => String(value ?? '').replace(/[&<>"']/g, char => ({'&':'&amp;','<':'&lt;','>':'&gt;','"':'&quot;',"'":'&#39;'}[char]!));
// Allowance percentages are whole numbers everywhere, whatever precision a provider reports.
const wholeNumber = new Intl.NumberFormat(undefined, { maximumFractionDigits: 0 });
const percent = (value: number | null | undefined) => value == null ? 'Unavailable' : wholeNumber.format(value);
const metric = (value: number | null | undefined, short = false) => value == null ? 'Unavailable' : (short ? compact : number).format(value);
const dateTime = (seconds: number | null) => seconds == null ? 'Not supplied' : new Date(seconds * 1000).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' });
function age(seconds: number) {
  const minutes = Math.max(0, Math.floor((Date.now() / 1000 - seconds) / 60));
  return minutes < 1 ? 'just now' : minutes < 60 ? `${minutes}m ago` : `${Math.floor(minutes / 60)}h ${minutes % 60}m ago`;
}
function windowName(window: Allowance) {
  const duration = window.durationMins;
  return duration == null ? window.label : `${window.label} · ${duration % 1440 === 0 ? `${duration / 1440}-day` : `${number.format(duration / 60)}-hour`} allowance`;
}
// Marker after the value, time left at this pace and an alert sentence under it; stale readings keep the plain look.
function alertParts(provider: string, windowId: string | null, remaining: number | null, resetsAt: number | null, restricted: boolean, stale: boolean) {
  const now = Date.now() / 1000;
  stale ||= resetsAt != null && resetsAt <= now;
  const facts = stale ? null : windowAlert(provider, windowId, remaining, resetsAt, restricted, state.forecasts, state.settings);
  const sentence = facts ? alertSentence(facts, dateTime) : '';
  const pacing = state.settings.showUnderuseHints && !stale && !restricted && !facts?.alert ? pacingSentence(windowForecast(provider, windowId, state.forecasts), dateTime) : '';
  const left = pacing || (stale || restricted ? '' : timeLeftSentence(provider, windowId, state.forecasts, now));
  const ledger = provider === 'Codex' || provider === 'Claude' || provider === 'Antigravity' ? provider.toLowerCase() as LedgerProvider : null;
  const worth = ledger && !restricted && !stale ? remainingWorth(state.consistency ?? {}, ledger, windowId, remaining) : '';
  return { alert: facts?.alert ?? null, mark: alertMark(facts?.alert ?? null), left: `${left ? `<p class="support ${pacing ? 'pacing' : 'time-left'}">${escape(left)}</p>` : ''}${worth ? `<p class="support">${escape(worth)}</p>` : ''}`, line: sentence ? `<p class="alert-line" role="status">${alertMark(facts!.alert)} ${escape(sentence)}</p>` : '' };
}
function openrouterCard() {
  const snapshot = state.openrouter;
  const stale = !state.openrouterConfigured || state.openrouterError != null || (snapshot && Date.now() / 1000 - snapshot.observedAt > 360);
  return `<article class="provider muted-card"><div class="provider-heading"><h3>OpenRouter</h3><span>Prepaid credits</span></div>
    ${snapshot ? `<span class="resource-label">Account balance</span><p class="unavailable">${usd.format(snapshot.balanceUsd)}</p><p class="connection-state ${stale ? 'warning-text' : ''}">${stale ? 'Last known balance' : 'OpenRouter credits API'} · ${age(snapshot.observedAt)}</p><p class="support">${metric(snapshot.importedTokens, true)} imported tokens since ${escape(snapshot.historySince ?? 'first import')}. Completed UTC days; today is not supplied.</p>` : '<p class="unavailable">Not connected</p><p class="support">Connect a management key in the native secure prompt to read account credit and token reports.</p>'}
    ${state.openrouterError || snapshot?.usageError ? `<p class="warning-text" role="status">${escape(state.openrouterError || snapshot?.usageError)}</p>` : ''}
    <button class="text-button" data-page="connections">Manage connection →</button></article>`;
}
function claudeCard() {
  const snapshot = state.claude;
  const windows = snapshot?.windows.filter(window => window.resetsAt != null && window.resetsAt > Date.now() / 1000) ?? [];
  const nativeUsage = snapshot?.source === 'Claude Code account usage';
  const stale = (nativeUsage ? state.claudeUsageError != null : !state.claudeEnabled || state.claudeError != null) || !snapshot?.quotaObservedAt || Date.now() / 1000 - snapshot.quotaObservedAt > 360;
  return `<article class="provider muted-card"><div class="provider-heading"><h3>Claude</h3><span>Account allowance + local tokens</span></div>
    ${windows.length ? `<div class="grok-metrics">${windows.map(window => { const alert = alertParts('Claude', window.id, window.remainingPercent, window.resetsAt, false, stale); return `<div><span class="resource-label">${escape(window.label)}</span><p class="unavailable">${percent(window.remainingPercent)}% left${alert.mark}</p><p class="support">Resets ${dateTime(window.resetsAt)}</p>${alert.left}${alert.line}</div>`; }).join('')}</div><p class="connection-state ${stale ? 'warning-text' : ''}">${stale ? 'Last known quota' : escape(snapshot?.source)} · ${snapshot?.quotaObservedAt ? age(snapshot.quotaObservedAt) : 'time unavailable'}</p>` : '<p class="unavailable">Quota unavailable</p>'}
    <p class="support">Shared Claude allowance, read through the signed-in Claude CLI every five minutes.</p>
    ${snapshot?.observedTokens != null ? `<p class="support"><strong>${metric(snapshot.observedTokens, true)}</strong> local tokens observed since ${dateTime(snapshot.observedSince)}.</p>` : ''}
    ${snapshot?.lastTokenAt != null ? `<p class="connection-state">Last token event · ${age(snapshot.lastTokenAt)}</p>` : ''}
    <p class="support">${state.claudeEnabled ? 'Updates arrive during Claude Code activity. Restart Claude Code after m-dash restarts to reconnect its token feed. Tokens cover this device while m-dash is running; other-device use is not included.' : 'Enable the reversible local feed in Settings. Your Claude sign-in stays with Claude Code.'}</p>
    ${state.claudeError ? `<p class="warning-text" role="status">${escape(state.claudeError)}</p>` : ''}
    ${state.claudeUsageError ? `<p class="warning-text" role="status">${escape(state.claudeUsageError)}</p>` : ''}
    <button class="text-button" data-page="connections">${state.claudeEnabled ? 'Manage feed' : 'Set up Claude'} →</button></article>`;
}
function antigravityCard() {
  const snapshot = state.antigravity;
  const stale = snapshot && (state.antigravityError != null || Date.now() / 1000 - snapshot.observedAt > 360);
  const windows = snapshot?.windows ?? [];
  const credits = snapshot?.credits ?? [];
  const requests = snapshot?.observedRequests ?? 0;
  const tokens = snapshot?.observedTokens ?? 0;
  const localUsage = [
    requests ? `<strong>${metric(requests, true)}</strong> local request${requests === 1 ? '' : 's'}` : '',
    tokens ? `<strong>${metric(tokens, true)}</strong> observed tokens` : '',
  ].filter(Boolean).join(' · ');
  return `<article class="provider muted-card"><div class="provider-heading"><h3>Antigravity</h3><span>${escape(snapshot?.plan ?? 'Google AI CLI')}</span></div>
    ${windows.length ? `<div class="grok-metrics">${windows.map(window => { const alert = alertParts('Antigravity', window.id, window.remainingPercent, window.resetsAt, window.blocked === true, !!stale); return `<div><span class="resource-label">${escape(windowName(window))}</span><p class="unavailable">${percent(window.remainingPercent)}% left${alert.mark}</p><p class="support">Resets ${dateTime(window.resetsAt)}</p>${window.blocked ? '<p class="warning-text">Disabled or restricted</p>' : ''}${alert.left}${alert.line}</div>`; }).join('')}</div>` : '<p class="unavailable">Not connected</p>'}
    ${credits.length ? `<div class="grok-metrics">${credits.map(credit => `<div><span class="resource-label">${escape(credit.label)}</span><p class="unavailable">${credit.unlimited ? 'Unlimited' : credit.balance == null ? 'Unavailable' : metric(Number(credit.balance))}</p></div>`).join('')}</div>` : ''}
    ${snapshot ? `<p class="connection-state ${stale ? 'warning-text' : ''}">${stale ? 'Last known quota' : escape(snapshot.source || 'Antigravity CLI')} · ${age(snapshot.observedAt)}</p>` : '<p class="support">Reads your signed-in agy CLI quota without sending prompts. Run agy once to sign in, then refresh.</p>'}
    ${localUsage ? `<p class="support">${localUsage} since ${dateTime(snapshot?.observedSince ?? null)}.</p>` : ''}
    ${snapshot?.lastTokenAt != null ? `<p class="connection-state">Last local request · ${age(snapshot.lastTokenAt)}</p>` : ''}
    ${state.settings.localLogs ? '' : '<p class="support">Turn on Local session logs in Settings to record Antigravity CLI, App, and IDE requests.</p>'}
    ${state.antigravityError ? `<p class="warning-text" role="status">${escape(state.antigravityError)}</p>` : ''}</article>`;
}
function grokCard() {
  const snapshot = state.grok;
  const stale = snapshot && (state.grokError != null || Date.now() / 1000 - snapshot.observedAt > 360);
  const grokAlert = alertParts('Grok', null, snapshot?.remainingPercent ?? null, snapshot?.periodEnd ? Date.parse(snapshot.periodEnd) / 1000 : null, false, !!stale);
  return `<article class="provider muted-card grok-card"><div class="provider-heading"><h3>Grok</h3><span>${escape(snapshot?.plan ?? 'CLI subscription')}</span></div>
    ${snapshot ? `<div class="grok-metrics"><div><span class="resource-label">Included allowance</span><p class="unavailable">${snapshot.remainingPercent == null ? 'Unavailable' : `${percent(snapshot.remainingPercent)}% left${grokAlert.mark}`}</p>${grokAlert.left}${grokAlert.line}</div><div><span class="resource-label">Prepaid balance</span><p class="unavailable">${snapshot.prepaidCents == null ? 'Unavailable' : usd.format(snapshot.prepaidCents / 100)}</p></div></div>
    <p class="connection-state ${stale ? 'warning-text' : ''}">${stale ? 'Last known values' : 'Grok CLI billing'} · ${age(snapshot.observedAt)}</p>
    <p class="support">Usage period ends ${snapshot.periodEnd ? escape(new Date(snapshot.periodEnd).toLocaleString(undefined, { month: 'short', day: 'numeric', hour: 'numeric', minute: '2-digit' })) : 'at an unspecified time'}.</p>
    <p class="support">${snapshot.remainingPercent == null ? 'The CLI did not supply an allowance percentage. ' : ''}Prepaid balance is separate from included usage. Token history and refill dates are not supplied.</p>` : '<p class="unavailable">Not connected</p><p class="support">Reads your Grok CLI sign-in and billing. Run grok login if sign-in is needed, then refresh.</p>'}
    ${state.grokError ? `<p class="warning-text" role="status">${escape(state.grokError)}</p>` : ''}</article>`;
}
function historyBars(snapshot: Snapshot) {
  const days = snapshot.dailyUsage.slice(-21);
  if (!days.length) return '<p class="empty">Daily history has not been supplied by Codex.</p>';
  const max = Math.max(...days.map(day => day.tokens), 1);
  return `<div class="chart" role="img" aria-label="Daily Codex token history. Exact values are available in the Daily history tab.">${days.map(day => `<div class="bar-cell"><div class="bar" style="height:${Math.max(2, day.tokens / max * 100)}%" title="${escape(day.date)}: ${number.format(day.tokens)} tokens"></div></div>`).join('')}</div><div class="chart-axis"><span>${escape(days[0].date)}</span><span>${escape(days.at(-1)!.date)}</span></div>`;
}
function outlook() {
  return `<section class="panel"><h2>Capacity outlook</h2><p class="support">Recent observed pace · estimates assume that pace continues.</p>${state.forecasts.length ? state.forecasts.map(forecast => {
    const stale = Date.now() / 1000 - forecast.observedAt > 360;
    const unavailable = stale || forecast.perHour == null;
    const creditPace = state.settings.showUnderuseHints && !stale && forecast.unit !== 'percentage points' && (forecast.resetsAt ?? 0) > Date.now() / 1000
      ? pacingSentence(forecast, dateTime) : '';
    const rate = forecast.unit === 'USD' ? usd.format(forecast.perHour ?? 0) : `${metric(forecast.perHour)} ${forecast.unit}`;
    const detail = stale ? 'Latest reading is stale; waiting for fresh activity.' : forecast.reason ?? (forecast.resetBeforeExhaustion ? `${forecast.unit === 'percentage points' ? 'Reset comes first' : 'Period ends before estimated exhaustion'} · ${dateTime(forecast.resetsAt)}.` : `Estimated exhaustion ${dateTime(forecast.exhaustsAt)}.`);
    return `<div class="forecast-row"><strong>${escape(forecast.provider)} · ${escape(forecast.label)}</strong><span class="forecast-rate">${unavailable ? 'Estimate unavailable' : `${rate} / hour`}</span><p class="support">${escape(detail)}</p>${creditPace ? `<p class="support pacing">${escape(creditPace)}</p>` : ''}${unavailable ? '' : `<p class="footnote">${forecast.sampleCount} readings over ${forecast.sampleMinutes} minutes · observed ${age(forecast.observedAt)}</p>`}</div>`;
  }).join('') : '<p class="empty">Connect an account to start observing resource use.</p>'}<p class="footnote">Recent burn rates require 3 readings spanning 15 minutes, using up to 6 hours of history. Dated balance targets use the latest balance and period end. Resets, top-ups, plan changes, corrections and gaps over 15 minutes start a new baseline. Prepaid credit estimates exclude included allowances.</p></section>`;
}
function overview() {
  const enabled = state.settings.providers;
  if (!Object.values(enabled).some(Boolean)) return '<section class="panel"><h2>Choose the accounts you use.</h2><p class="empty">Collection is paused. Enable a provider in Settings to start monitoring its allowances or credits.</p><button class="refresh" data-page="connections">Open Settings</button></section>';
  const snapshot = state.snapshot;
  const stale = snapshot && (state.error != null || Date.now() / 1000 - snapshot.observedAt > 360);
  const status = snapshot ? stale ? 'Last known values' : 'Provider reported' : 'Waiting for account data';
  return `${enabled.codex ? `<section class="provider primary-card" aria-labelledby="codex-heading">
    <div class="provider-heading"><div><div class="eyebrow">CONNECTED THROUGH CODEX CLI</div><h2 id="codex-heading">Codex <span>${escape(snapshot?.plan ?? '')}</span></h2></div><span class="badge ${stale ? 'warning' : ''}">${status}</span></div>
    ${snapshot ? `
      <div class="resources">${snapshot.windows.length ? snapshot.windows.map(window => { const alert = alertParts('Codex', window.id, window.remainingPercent, window.resetsAt, window.blocked === true || snapshot.ordinaryUsageAllowed === false, !!stale); return `<div class="allowance"><div class="resource-label">${escape(windowName(window))}</div><div class="resource-value">${percent(window.remainingPercent)}<span>% left</span>${alert.mark}</div><meter class="${alert.alert ? `alert-${alert.alert}` : ''}" min="0" max="100" value="${window.remainingPercent}" aria-label="${escape(window.label)} remaining">${window.remainingPercent}%</meter><div class="support">${percent(window.usedPercent)}% used · resets ${dateTime(window.resetsAt)}</div>${window.blocked ? '<p class="warning-text">Provider reports a spending restriction</p>' : ''}${alert.left}${alert.line}</div>`; }).join('') : '<p class="empty">No allowance window was supplied.</p>'}
      <div class="resource"><div class="resource-label">Available resets</div><div class="resource-value">${metric(snapshot.availableResets)}</div><div class="support">${snapshot.resetDetails.some(row => row.expiresAt != null) ? `Next expiry ${dateTime(Math.min(...snapshot.resetDetails.flatMap(row => row.expiresAt == null ? [] : [row.expiresAt])))}` : 'Expiry details not supplied'}</div></div>
      ${snapshot.credits.length ? snapshot.credits.map(credit => `<div class="resource"><div class="resource-label">${escape(credit.label)} credits</div><div class="resource-value credits-value">${credit.unlimited ? 'Unlimited' : credit.balance == null ? 'Unavailable' : metric(Number(credit.balance))}</div><div class="support">Provider credit units · refill date not supplied</div></div>`).join('') : '<div class="resource"><div class="resource-label">Credits</div><div class="resource-value credits-value">Unavailable</div><div class="support">No credit balance supplied</div></div>'}</div>
      <div class="provider-footer"><span class="${snapshot.ordinaryUsageAllowed === false ? 'warning-text' : ''}">${snapshot.ordinaryUsageAllowed === true ? 'Included usage is available' : snapshot.ordinaryUsageAllowed === false ? 'Included usage is currently restricted' : 'Usage permission not supplied'}</span><span>Observed ${age(snapshot.observedAt)}</span></div>
    ` : `<p class="empty">${state.refreshing ? 'Reading your Codex account…' : 'Refresh to read your existing Codex sign-in. No model requests are made.'}</p>`}
  </section>` : ''}
  <div class="secondary-providers">${enabled.claude ? claudeCard() : ''}${enabled.antigravity ? antigravityCard() : ''}${enabled.grok ? grokCard() : ''}${enabled.openrouter ? openrouterCard() : ''}</div>
  <div class="detail-grid">${enabled.codex ? `<section class="panel"><div class="section-heading"><h2>Token activity</h2><button class="text-button" data-page="history">View daily history →</button></div>${snapshot ? `<div class="totals"><div><span class="resource-label">Account lifetime</span><strong title="${metric(snapshot.lifetimeTokens)}">${metric(snapshot.lifetimeTokens, true)}</strong></div><div><span class="resource-label">Peak reported day</span><strong title="${metric(snapshot.peakDailyTokens)}">${metric(snapshot.peakDailyTokens, true)}</strong></div></div>${historyBars(snapshot)}` : '<p class="empty">Token history will appear after a successful account read.</p>'}<p class="footnote">Codex account totals. Provider day labels are preserved; day timezone and reporting delay are not specified.</p>${snapshot?.usageError ? `<p class="warning-text">${escape(snapshot.usageError)}</p>` : ''}</section>` : ''}
  ${outlook()}</div>`;
}
function history() {
  const sources = (['codex', 'claude', 'antigravity', 'openrouter'] as const).filter(provider => state.settings.providers[provider]);
  if (!sources.length) return '<section class="panel"><h2>Daily token history</h2><p class="empty">No enabled provider supplies token history. Saved history is kept when you turn an account off.</p><button class="text-button" data-page="connections">Choose providers in Settings →</button></section>';
  if (!sources.includes(historyProvider)) historyProvider = sources[0];
  const snapshot = historyProvider === 'codex' ? state.snapshot : historyProvider === 'claude' ? state.claude : historyProvider === 'antigravity' ? state.antigravity : state.openrouter;
  const description = historyProvider === 'codex' ? 'Provider-reported account day buckets, retained across refreshes. Provider day labels are preserved; the newest day can be incomplete or delayed.' : historyProvider === 'claude' ? 'Local Claude Code tokens collected while this dashboard was running, grouped by UTC day. Includes input, output, cache reads and cache creation. This is observed history, not account lifetime usage.' : historyProvider === 'antigravity' ? 'Token counts reported in Antigravity CLI, App, and IDE transcripts, grouped by UTC day. Includes input, output, cache reads, and cache writes when reported. Enable Local session logs in Settings to collect them.' : 'Account token reports for completed UTC days. Today is unavailable. Imports update the previous 30 days and retain older days. Input plus output; cache and reasoning subsets are not counted again. Replacing the management key starts separate history.';
  return `<section class="panel"><div class="section-heading"><h2>Daily token history</h2><select id="history-provider" aria-label="Token history source">${sources.map(value => `<option value="${value}" ${historyProvider === value ? 'selected' : ''}>${providerNames[value]}${value === 'claude' || value === 'antigravity' ? ' · local observed' : value === 'openrouter' ? ' · imported' : ' account'}</option>`).join('')}</select></div><p class="support">${description}</p>${snapshot?.dailyUsage.length ? `<table><caption class="sr-only">${escape(historyProvider)} daily token totals</caption><thead><tr><th scope="col">${historyProvider === 'codex' ? 'Provider day' : 'UTC day'}</th><th scope="col" class="numeric">Tokens</th></tr></thead><tbody>${[...snapshot.dailyUsage].reverse().map(day => `<tr><td>${escape(day.date)}</td><td class="numeric">${metric(day.tokens)}</td></tr>`).join('')}</tbody></table>` : '<p class="empty">No daily history has been reported.</p>'}</section>`;
}
type Threshold = keyof AlertThresholds | 'underuseThresholdPercent';
function connections() {
  settingsDraft ??= structuredClone(state.settings);
  const draft = settingsDraft;
  const enabled = state.settings.providers;
  const ping = state.claudePing;
  const threshold = (field: Threshold, label: string, min: number, max: number) =>
    `<label>${label}<input id="${field}" data-threshold="${field}" type="number" min="${min}" max="${max}" step="any" required value="${Number.isFinite(draft[field]) ? draft[field] : ''}"></label>`;
  const descriptions: Record<Provider, string> = {
    codex: 'Signed-in Codex CLI · plan and allowance windows detected automatically',
    claude: 'Signed-in native Claude Code CLI · account allowances and optional local tokens',
    antigravity: 'Signed-in Antigravity CLI (agy) · Google AI quota pools and local transcript tokens',
    grok: 'Signed-in Grok CLI · included allowance and prepaid balance when supplied',
    openrouter: 'Management key · prepaid account credits and imported token history',
  };
  return `<section id="provider-preferences" class="panel settings-panel"><h2>${state.needsSetup ? 'Welcome. Choose the accounts you use.' : 'Settings'}</h2>
    <p class="support">Monitor any combination of accounts. Turning a provider off pauses collection and hides its cards; saved history and credentials stay on this device.</p>
    <form id="preferences"><fieldset ${setupBusy ? 'disabled' : ''}><legend>Providers to monitor</legend><div class="provider-options">${(Object.keys(providerNames) as Provider[]).map(provider => `<label class="setting-choice"><input id="provider-${provider}" type="checkbox" data-provider="${provider}" ${draft.providers[provider] ? 'checked' : ''}><span><strong>${providerNames[provider]}</strong><small>${descriptions[provider]}</small></span></label>`).join('')}</div></fieldset>
    <fieldset ${setupBusy ? 'disabled' : ''}><legend>Tray icon and compact strip</legend><label class="setting-mode" for="compact-mode">Allowance windows <select id="compact-mode"><option value="auto" ${draft.compactWindows == null ? 'selected' : ''}>Choose automatically</option><option value="custom" ${draft.compactWindows != null ? 'selected' : ''}>Choose up to four</option></select></label>
    <p class="support">Automatic uses reported windows, prioritizing one per enabled provider, then weekly windows, up to four bars. All reported windows remain in the full dashboard. OpenRouter credits appear in the dashboard.</p>
    ${draft.compactWindows == null ? '' : `<div class="compact-options">${compactChoices.filter(choice => draft.providers[choice.provider]).map(choice => `<label class="setting-choice"><input id="window-${choice.id}" type="checkbox" data-window="${choice.id}" ${draft.compactWindows!.includes(choice.id) ? 'checked' : ''}><span>${choice.label}</span></label>`).join('') || '<p class="support">Select a provider with allowances above.</p>'}</div><p class="footnote">A selected window stays unavailable if your provider does not supply it. Limits are read from your account; no Plus/Pro setting is needed.</p>`}</fieldset>
    <fieldset ${setupBusy ? 'disabled' : ''}><legend>Allowance alerts and pacing</legend>
      <div class="usage-filters thresholds">
        ${threshold('warningRemainingPercent', 'Warn below (% remaining)', 1, 90)}
        ${threshold('criticalRemainingPercent', 'Critical below (% remaining)', 0.5, draft.warningRemainingPercent)}
        ${threshold('underuseThresholdPercent', 'Pacing hint above (% projected unused)', 5, 95)}
      </div>
      <label class="setting-choice"><input id="show-underuse" type="checkbox" ${draft.showUnderuseHints ? 'checked' : ''}><span>Show pacing hints for allowances and dated credit balances</span></label>
    </fieldset>
    <fieldset ${setupBusy ? 'disabled' : ''}><legend>Local session logs</legend><label class="setting-choice"><input id="local-logs" type="checkbox" ${draft.localLogs ? 'checked' : ''}><span><strong>Read Codex, Claude Code, and Antigravity session logs on this computer</strong><small>Records requests, reported token counts, and available model and project folder names, including sessions run while m-dash was closed. Project names stay on this device.</small></span></label></fieldset>
    <div class="settings-actions"><button id="save-settings" class="refresh" type="submit" ${setupBusy ? 'disabled' : ''}>${setupBusy ? 'Saving…' : state.needsSetup ? 'Save and continue' : 'Save settings'}</button><button id="discard-settings" class="text-button" type="button" ${setupBusy ? 'disabled' : ''}>Revert changes</button><span class="support">Changes apply after saving.</span></div>${noticeLine('preferences')}</form></section>
    ${usageRelayPanel()}
    <section class="panel settings-panel"><h2>Mobile companion</h2><p>Opt-in encrypted sharing with Android. Credentials and pings stay here.</p><button id="mobile-sync" class="refresh">Set up mobile sync</button></section>
    <section class="panel settings-panel"><h2>Automatic window start</h2>
    <div class="connection-row"><div><h3>Claude ping</h3><p>Start an idle five-hour window with one <strong>ping</strong> to <strong>Haiku 5.5 at low effort</strong>. Off by default. This consumes usage; review the notice before enabling.</p><p>Runs while m-dash is open, including in the menu bar. Use on only one computer per account. Turning off stops future requests; a request already submitted may finish.</p><p role="status">${escape(ping.message)}${ping.lastAttempt ? ` Last attempt: ${dateTime(ping.lastAttempt)}.${ping.lastTokens != null ? ` CLI-reported tokens: ${metric(ping.lastTokens)}.` : ''}` : ''}</p>${noticeLine('claudePing')}</div><button id="claude-ping-toggle" class="refresh" role="switch" aria-checked="${ping.enabled}" aria-label="Automatic Claude ping" ${setupBusy || (!enabled.claude && !ping.enabled) ? 'disabled' : ''}>${ping.enabled ? 'On · turn off' : 'Off · enable…'}</button></div>
    <p class="support">Codex automatic pings are pending account testing and cannot be enabled.</p></section>
    ${Object.values(enabled).some(Boolean) ? `<section class="panel settings-panel"><h2>Account connections</h2><p class="support">Sign in through each provider’s own CLI. m-dash does not buy credits or redeem resets. Model requests occur only if you separately enable Claude ping.</p>
    ${enabled.codex ? `<div class="connection-row"><div><h3>Codex CLI</h3><p>Install Codex CLI and sign in with your subscription, then refresh. Plus, Pro and other plan names and limits come from the account response. No subscription credentials are copied into m-dash.</p>${state.error ? `<p class="warning-text">${escape(state.error)}</p>` : ''}</div><span class="badge ${state.error ? 'warning' : ''}">${state.error ? 'Needs attention' : state.snapshot ? `Detected: ${escape(state.snapshot.plan ?? 'account')}` : 'Awaiting read'}</span></div>` : ''}
    ${enabled.claude ? `<div class="connection-row"><div><h3>Claude</h3><p>Account allowances are read through your signed-in native Claude CLI every five minutes. This integration uses an experimental Claude contract; a CLI change may require an m-dash update.</p><p>${state.claudeEnabled ? 'Local token feed enabled. Restart Claude Code after setup or restarting m-dash, and keep m-dash running during ordinary work.' : 'Enable the optional local feed for observed token history. Existing custom statuslines or telemetry are preserved and may require manual composition.'}</p><p>Disabling the local feed restores the settings m-dash added and keeps history. Turning off the Claude provider also stops recording local events, but leaves the feed setup in place.</p>${state.claudeUsageError ? `<p class="warning-text">Account usage: ${escape(state.claudeUsageError)}</p>` : ''}${state.claudeError ? `<p class="warning-text">Local feed: ${escape(state.claudeError)}</p>` : ''}${noticeLine('claudeFeed')}</div><button id="claude-toggle" class="refresh" ${setupBusy ? 'disabled' : ''}>${state.claudeEnabled ? 'Disable local feed' : 'Enable local feed'}</button></div>` : ''}
    ${enabled.grok ? `<div class="connection-row"><div><h3>Grok CLI</h3><p>Install the Grok CLI and run grok login, then refresh. Your sign-in supplies plan and billing information; missing allowance percentages stay unavailable.</p>${state.grokError ? `<p class="warning-text">${escape(state.grokError)}</p>` : ''}</div><span class="badge ${state.grokError ? 'warning' : ''}">${state.grokError ? 'Needs attention' : state.grok ? 'Billing connected' : 'Awaiting read'}</span></div>` : ''}
    ${enabled.antigravity ? `<div class="connection-row"><div><h3>Antigravity CLI (agy)</h3><p>Install Antigravity CLI (agy) and sign in with your Google account, then refresh. m-dash reads quota via agy’s statusLine payload every five minutes without sending prompts or modifying your agy settings.</p>${state.antigravityError ? `<p class="warning-text">${escape(state.antigravityError)}</p>` : ''}</div><span class="badge ${state.antigravityError ? 'warning' : ''}">${state.antigravityError ? 'Needs attention' : state.antigravity ? `Detected: ${escape(state.antigravity.plan ?? 'account')}` : 'Awaiting read'}</span></div>` : ''}
    ${enabled.openrouter ? `<div class="connection-row"><div><h3>OpenRouter</h3><p>${state.openrouterConfigured ? 'Management key saved in your system’s secure credential store.' : 'Account-wide reports require an OpenRouter management key.'} Enter the key in the native secure prompt. The key never enters this web interface. Management keys can administer API keys and budgets; m-dash calls only the read-only credit and activity endpoints.</p><p>Disconnect removes the saved key and keeps local history. Replacing the key starts separate history. <button id="openrouter-settings" class="text-button">OpenRouter management keys ↗</button></p>${state.openrouterError ? `<p class="warning-text">${escape(state.openrouterError)}</p>` : ''}${noticeLine('openrouter')}</div><div class="connection-actions"><button id="openrouter-connect" class="refresh" ${setupBusy ? 'disabled' : ''}>${state.openrouterConfigured ? 'Replace key' : 'Connect key'}</button>${state.openrouterConfigured ? `<button id="openrouter-disconnect" class="text-button" ${setupBusy ? 'disabled' : ''}>Disconnect</button>` : ''}</div></div>` : ''}</section>` : ''}`;
}
const hostOf = (url: string) => { try { return new URL(url).host; } catch { return url; } };

function usageRelayPanel() {
  if (usageRelay === undefined) { if (!usageRelayLoading) { usageRelayLoading = true; void loadUsageRelay(); } return ''; }
  const intro = '<p>Shares per-request token counts between your own computers, and receives usage from Claude Code cloud sessions, through your relay. The relay keeps token counts, model and request identifiers for 14 days; prompts, content and email addresses are dropped before storage. Off unless you set it up.</p>';
  const body = usageRelay ? `<p class="support">Connected to ${escape(usageRelay.endpoint)}.</p>
    <h3>Claude Code cloud sessions</h3><p class="support">Paste this into each cloud environment's <strong>Setup script</strong>, replacing any previous m-dash setup. Remove any old direct relay URL from the environment variables. Add <strong>${escape(hostOf(usageRelay.endpoint))}</strong> to its allowed domains under Network access. New sessions use a local forwarder that keeps exporter headers inside the cloud VM. The script contains this channel's write secret. Keep it private.</p>
    <textarea id="usage-relay-env" class="code-block" readonly rows="6" aria-label="Cloud environment setup script">${escape(usageRelay.cloudSetup)}</textarea><button id="copy-usage-env" class="text-button" type="button">Copy setup script</button>
    <h3>Your other computers</h3><p class="support">On another computer running m-dash, paste this code under <strong>Join a usage channel</strong>. Anyone with it can read your shared usage; keep it private.</p>
    <textarea id="usage-relay-code" class="code-block" readonly rows="2" aria-label="Usage channel code">${escape(usageRelay.code)}</textarea><button id="copy-usage-code" class="text-button" type="button">Copy code</button>
    ${state.usageRelayError ? `<p class="warning-text">Last exchange: ${escape(state.usageRelayError)}</p>` : ''}
    <div class="connection-actions"><button id="usage-relay-leave" class="text-button" type="button" ${setupBusy ? 'disabled' : ''}>Disconnect this computer</button><button id="usage-relay-delete" class="text-button" type="button" ${setupBusy ? 'disabled' : ''}>Delete channel and shared rows</button></div>`
    : `<label class="setting-mode" for="usage-relay-endpoint">Relay <input id="usage-relay-endpoint" type="url" placeholder="https://relay.example.com" value="${escape(usageRelayEndpoint)}"></label>
    <label class="setting-mode" for="usage-relay-enrollment">Enrollment secret <input id="usage-relay-enrollment" type="password" autocomplete="off" placeholder="Leave empty to use this computer's relay setup"></label>
    <button id="usage-relay-create" class="refresh" type="button" ${setupBusy ? 'disabled' : ''}>Create usage channel</button>
    <label class="setting-mode" for="usage-relay-join">Join a usage channel <input id="usage-relay-join" type="password" autocomplete="off" placeholder="mdash-usage1:…"></label>
    <button id="usage-relay-join-button" class="text-button" type="button" ${setupBusy ? 'disabled' : ''}>Join</button>`;
  return `<section id="usage-relay-panel" class="panel settings-panel"><h2>Cloud sessions and other computers</h2>${intro}${body}${noticeLine('usageRelay')}</section>`;
}
async function loadUsageRelay() {
  try { usageRelay = await invoke<UsageRelay | null>('usage_relay_status'); usageRelayEndpoint = (await invoke<string | null>('sync_relay')) ?? ''; }
  catch (error) { usageRelay = null; setNotice('usageRelay', typeof error === 'string' ? error : 'The usage channel could not be read.'); }
  render('refresh');
}
async function usageRelayAction(command: string, args: Record<string, unknown>, done: string) {
  setupBusy = true; notice = null; render();
  try { usageRelay = await invoke<UsageRelay | null>(command, args); setNotice('usageRelay', done); }
  catch (error) { setNotice('usageRelay', typeof error === 'string' ? error : 'The usage channel could not be changed.'); }
  setupBusy = false; render();
}
function usageChannelId(code: string): string | null {
  // The native status exposes the public ID inside the versioned join code.
  const encoded = /^mdash-usage1:([\w-]+)$/.exec(code)?.[1];
  if (!encoded) return null;
  try {
    const { id } = JSON.parse(atob(encoded.replace(/-/g, '+').replace(/_/g, '/')));
    return typeof id === 'string' && /^[\w-]{43}$/.test(id) ? id : null;
  } catch { return null; }
}
async function deleteUsageChannel() {
  const channel = usageRelay;
  if (!channel || setupBusy) return;
  const id = usageChannelId(channel.code);
  if (!id) {
    setNotice('usageRelay', 'The channel ID could not be read. The channel was kept.');
    render('refresh');
    return;
  }
  const confirmed = await confirmAction('usage-relay-delete', 'Delete channel and shared rows?',
    `<p>This permanently deletes usage channel <strong>${escape(id)}</strong> on <strong>${escape(channel.endpoint)}</strong> and all its shared rows from the relay. Other computers and cloud sessions will lose access.</p>`,
    'Delete channel and shared rows');
  if (confirmed && usageRelay === channel && !setupBusy) {
    await usageRelayAction('usage_relay_leave', { delete: true }, 'Channel deleted from the relay. Other computers and cloud sessions can no longer use it.');
    if (document.activeElement === document.body) {
      document.getElementById(usageRelay ? 'usage-relay-delete' : 'usage-relay-endpoint')?.focus();
    }
  }
}
function render(mode: 'replace' | 'refresh' = 'replace') {
  if (page === 'consistency' && !awayOpened) {
    const now = Date.now();
    away.start = localDateTime(now - 8 * 3600_000);
    away.end = localDateTime(now);
    awayOpened = true;
  }
  const focused = document.activeElement as HTMLElement | null;
  const focusId = focused?.id;
  const focusPage = focused?.dataset.page;
  const enabledCount = Object.values(state.settings.providers).filter(Boolean).length;
  const html = `<header><div class="brand"><div class="brand-mark" aria-hidden="true">M<span>-</span></div><div><strong>m-dash</strong><span>AI resource monitor</span></div></div><div class="header-end"><div class="header-status"><span class="status-dot"></span>Local to this device</div><img class="portfolio-mark" src="${brandMark}" alt="CND monogram" width="84" height="63"></div></header>
    <main><div class="title-row"><div><p class="eyebrow">YOUR AVAILABLE CAPACITY</p><h1>Know what’s left.</h1><p class="intro">Your AI allowances, credits, and resets. Sources always in view.</p></div><button id="refresh" class="refresh" ${state.refreshing || !enabledCount ? 'disabled' : ''}>${state.refreshing ? 'Refreshing…' : 'Refresh accounts'}</button></div>
    <nav aria-label="Dashboard views">${(['overview', 'history', 'consistency', 'usage', 'connections'] as const).map(tab => `<button data-page="${tab}" class="tab ${page === tab ? 'active' : ''}" aria-current="${page === tab ? 'page' : 'false'}">${tab === 'history' ? 'Daily history' : tab === 'consistency' ? 'Allowance vs tokens' : tab === 'usage' ? 'Usage log' : tab === 'connections' ? 'Settings' : 'Overview'}</button>`).join('')}<span>${enabledCount ? `${enabledCount} provider${enabledCount === 1 ? '' : 's'} enabled` : 'Collection paused'}</span></nav>
    ${appError ? `<div class="error" role="alert">${escape(appError)}</div>` : ''}
    ${state.settings.providers.codex && state.error ? `<div class="error" role="status"><strong>Couldn’t refresh Codex.</strong> ${escape(state.error)}${state.snapshot ? ' Showing the last successful observation.' : ''}</div>` : ''}
    <div id="dashboard-page">${page === 'overview' ? overview() : page === 'history' ? history() : page === 'consistency' ? noticeLine('ledger') + awayUsagePanel(away, state.consistency, state.settings.providers) + consistencyPage(state.consistency ?? {}, state.settings.providers, state.settings.localLogs, state.claudeEnabled, state.ledgerDays || 28, state.computers ?? {}, state.usageChannel ?? false) : page === 'usage' ? (ledgerProviders().length ? breakdownPanels(breakdownDays, breakdowns, breakdownError) : '') + usageLogPage(currentUsageFilter(), usageList, usageError, ledgerProviders(), state.consistency ?? {}) : connections()}</div>
    <footer><span>m-dash ${escape(appVersion)} · Use the tray to open, refresh or quit</span><span>${state.nextRefresh ? `Next refresh ${dateTime(state.nextRefresh)}` : enabledCount ? 'Connect an account to collect readings' : 'Collection paused'}</span></footer></main>`;
  if (mode === 'refresh') updateView(root, html);
  else root.innerHTML = html;
  if (focused?.isConnected) return;
  if (focusId) document.getElementById(focusId)?.focus({ preventScroll: true });
  else if (focusPage) root.querySelector<HTMLButtonElement>(`[data-page="${focusPage}"]`)?.focus({ preventScroll: true });
}

function bindActions() {
  function on<K extends keyof HTMLElementEventMap>(type: K, selector: string, action: (control: HTMLElement, event: HTMLElementEventMap[K]) => void) {
    root.addEventListener(type, event => {
      const control = event.target instanceof Element && event.target.closest<HTMLElement>(selector);
      if (control) action(control, event);
    });
  }
  const click = (selector: string, action: (control: HTMLElement) => void) => on('click', selector, action);
  click('#refresh', refresh);
  on('input', '#away-start', control => { away.start = (control as HTMLInputElement).value; });
  on('input', '#away-end', control => { away.end = (control as HTMLInputElement).value; });
  on('submit', '#away-review', (_, event) => {
    event.preventDefault();
    if (!away.busy) void reviewAwayUsage();
  });
  click('[data-page]', button => { page = button.dataset.page as typeof page; notice = null; if (page === 'usage') reloadUsage(); render(); });
  click('[data-breakdown-days]', button => {
    const days = Number(button.dataset.breakdownDays);
    if (days === breakdownDays && !breakdownError) return;
    breakdownDays = days;
    void loadBreakdowns();
    render('refresh');
  });
  const openUsage = (element: HTMLElement) => showUsage({ provider: element.dataset.usageProvider as LedgerProvider, ...(element.dataset.usageDay ? { date: element.dataset.usageDay, where: '', model: '', purpose: '' } : { date: '', where: element.dataset.usageWhere ?? '', model: element.dataset.usageModel ?? '', purpose: element.dataset.usagePurpose ?? '' }) });
  click('[data-usage-provider]', openUsage);
  on('keydown', 'tr[data-usage-provider]', (row, event) => { if (event.key === 'Enter' || event.key === ' ') { event.preventDefault(); openUsage(row); } });
  const usageInput = (id: string, change: (value: string) => Partial<UsageFilter>) => on('change', id, control => showUsage(change((control as HTMLInputElement | HTMLSelectElement).value)));
  usageInput('#usage-provider', value => ({ provider: value as LedgerProvider, where: '', model: '', purpose: '' }));
  usageInput('#usage-days', value => value ? { days: Number(value), date: '' } : {});
  usageInput('#usage-date', value => ({ date: value }));
  usageInput('#usage-where', value => ({ where: value }));
  usageInput('#usage-model', value => ({ model: value }));
  usageInput('#usage-purpose', value => ({ purpose: value }));
  click('#usage-reset', () => showUsage({ ...emptyFilter(currentUsageFilter().provider, state.ledgerDays || 28) }));
  click('#usage-prev', () => { const filter = currentUsageFilter(); showUsage({ page: Math.max(0, filter.page - 1) }); });
  click('#usage-next', () => { const filter = currentUsageFilter(); showUsage({ page: filter.page + 1 }); });
  click('#copy-usage', button => {
    const { provider, ...rest } = currentUsageFilter();
    void invoke<{ csv: string; truncated: boolean }>('usage_list', { provider, filter: rest, csv: true })
      .then(result => navigator.clipboard.writeText(result.csv).then(() => { button.textContent = result.truncated ? 'Copied first 20,000' : 'Copied'; }))
      .catch(() => { button.textContent = 'Copy failed'; });
  });
  on('change', '#history-provider', control => {
    const next = (control as HTMLSelectElement).value;
    if (next === 'codex' || next === 'claude' || next === 'antigravity' || next === 'openrouter') historyProvider = next;
    render();
  });
  click('#mobile-sync', openMobileSync);
  const copy = (button: string, source: string) => click(button, target => {
    navigator.clipboard.writeText(root.querySelector<HTMLTextAreaElement>(source)!.value).then(() => { target.textContent = 'Copied'; }, () => { target.textContent = 'Copy failed'; });
  });
  copy('#copy-usage-env', '#usage-relay-env'); copy('#copy-usage-code', '#usage-relay-code');
  click('#usage-relay-create', () => { void usageRelayAction('usage_relay_create', { endpoint: root.querySelector<HTMLInputElement>('#usage-relay-endpoint')!.value.trim(), enrollment: root.querySelector<HTMLInputElement>('#usage-relay-enrollment')!.value.trim() }, 'Usage channel created. Add the variables to your cloud environments and the code to your other computers.'); });
  click('#usage-relay-join-button', () => { void usageRelayAction('usage_relay_join', { code: root.querySelector<HTMLInputElement>('#usage-relay-join')!.value }, 'Joined. Shared usage arrives with the next refresh.'); });
  click('#usage-relay-leave', () => { void usageRelayAction('usage_relay_leave', { delete: false }, 'This computer left the usage channel. Shared rows already received are kept.'); });
  click('#usage-relay-delete', deleteUsageChannel);
  const ledgerAction = (command: string, args: Record<string, unknown>) => { void invoke<Dashboard>(command, args).then(next => { state = next; setNotice('ledger', ''); render(); }, error => { setNotice('ledger', String(error)); render(); }); };
  click('#device-name-save', () => { ledgerAction('set_device_name', { name: root.querySelector<HTMLInputElement>('#device-name')!.value }); });
  click('[data-ledger-add]', button => {
    const provider = button.dataset.ledgerAdd!;
    ledgerAction('add_ledger_mark', { provider, date: root.querySelector<HTMLInputElement>(`#ledger-date-${provider}`)!.value, plan: root.querySelector<HTMLInputElement>(`#ledger-plan-${provider}`)!.checked, text: root.querySelector<HTMLInputElement>(`#ledger-text-${provider}`)!.value });
  });
  click('[data-ledger-remove]', button => {
    ledgerAction('remove_ledger_mark', { provider: button.dataset.ledgerRemove, at: Number(button.dataset.at), kind: button.dataset.kind });
  });
  click('[data-ledger-days]', button => {
    void invoke<Dashboard>('set_ledger_days', { days: Number(button.dataset.ledgerDays) }).then(next => { state = next; render(); }, error => { setNotice('ledger', String(error)); render(); });
  });
  click('#copy-ledger', button => {
    navigator.clipboard.writeText(ledgerCsv(state.consistency ?? {})).then(() => { button.textContent = 'Copied'; }, () => { button.textContent = 'Copy failed'; });
  });
  click('#claude-ping-toggle', toggleClaudePing);
  click('#claude-toggle', toggleClaude);
  click('#openrouter-settings', () => { void invoke('open_openrouter_settings').catch(error => { setNotice('openrouter', String(error)); render(); }); });
  click('#openrouter-connect', () => { void setupOpenRouter(true); });
  click('#openrouter-disconnect', () => { void setupOpenRouter(false); });
  on('submit', '#preferences', (_, event) => { event.preventDefault(); void savePreferences(); });
  click('#discard-settings', () => { settingsDraft = structuredClone(state.settings); notice = null; render(); });
  on('change', '[data-provider]', control => {
    const input = control as HTMLInputElement;
    const draft = settingsDraft!;
    draft.providers[input.dataset.provider as Provider] = input.checked;
    if (draft.compactWindows) draft.compactWindows = draft.compactWindows.filter(id => draft.providers[compactChoices.find(choice => choice.id === id)!.provider]);
    render();
  });
  on('input', '[data-threshold]', control => {
    const input = control as HTMLInputElement;
    const field = input.dataset.threshold as Threshold;
    settingsDraft![field] = input.valueAsNumber;
    if (field === 'warningRemainingPercent') root.querySelector<HTMLInputElement>('#criticalRemainingPercent')!.max = input.value;
  });
  on('change', '#show-underuse', control => { settingsDraft!.showUnderuseHints = (control as HTMLInputElement).checked; });
  on('change', '#local-logs', control => { settingsDraft!.localLogs = (control as HTMLInputElement).checked; });
  on('change', '#compact-mode', control => {
    settingsDraft!.compactWindows = (control as HTMLSelectElement).value === 'auto' ? null : compactChoices.filter(choice => settingsDraft!.providers[choice.provider]).slice(0, 4).map(choice => choice.id);
    render();
  });
  on('change', '[data-window]', control => {
    const input = control as HTMLInputElement;
    const selected = settingsDraft!.compactWindows!;
    const id = input.dataset.window as CompactWindow;
    if (input.checked && selected.length >= 4) { setNotice('preferences', 'Choose at most four allowance windows. Uncheck one before adding another.'); }
    else { settingsDraft!.compactWindows = input.checked ? [...selected, id] : selected.filter(window => window !== id); notice = null; }
    render();
  });
}
async function savePreferences() {
  if (!settingsDraft) return;
  setupBusy = true; notice = null; render();
  try {
    state = await invoke<Dashboard>('save_settings', { settings: settingsDraft });
    settingsDraft = null;
    setNotice('preferences', Object.values(state.settings.providers).some(Boolean)
      ? 'Settings saved. Enabled accounts will refresh automatically; saved history is retained.'
      : 'Settings saved. Collection is paused; saved history is retained.');
  } catch (error) { setNotice('preferences', typeof error === 'string' ? error : 'Settings could not be saved. Your previous choices were retained.'); }
  setupBusy = false; render();
}
function confirmAction(triggerId: string, title: string, message: string, action: string): Promise<boolean> {
  const dialog = document.createElement('dialog');
  dialog.className = 'confirm-dialog';
  dialog.setAttribute('aria-labelledby', 'confirm-title');
  dialog.setAttribute('aria-describedby', 'confirm-message');
  dialog.innerHTML = `<h2 id="confirm-title">${escape(title)}</h2><div id="confirm-message">${message}</div>
    <form method="dialog" class="settings-actions"><button value="cancel" autofocus>Cancel</button><button value="confirm" class="refresh">${escape(action)}</button></form>`;
  document.body.append(dialog);
  return new Promise(resolve => {
    dialog.addEventListener('close', () => {
      const confirmed = dialog.returnValue === 'confirm';
      dialog.remove();
      document.getElementById(triggerId)?.focus();
      resolve(confirmed);
    }, { once: true });
    dialog.showModal();
  });
}
async function toggleClaudePing() {
  const enabled = !state.claudePing.enabled;
  if (enabled && !(await confirmAction('claude-ping-toggle', 'Enable automatic Claude pings?',
    `<p>When an eligible five-hour window is idle, m-dash will send the prompt <strong>ping</strong> through your signed-in Claude Code CLI using <strong>Haiku 5.5 at low effort</strong>.</p>
    <p><strong>This consumes subscription usage, including applicable weekly allowance.</strong> The CLI adds context, so the request uses more than the word “ping” and its exact token cost is not fixed.</p>
    <p><strong>If extra usage is enabled with Claude, it may also consume paid credits.</strong> Starting a window does not refill your allowance immediately or guarantee capacity later.</p>
    <p>This applies to your current Claude account on this computer. Enable it on only one computer per account. You can turn it off at any time.</p>`,
    'Enable automatic pings'))) return;
  setupBusy = true; notice = null; render();
  try {
    state = await invoke<Dashboard>('set_claude_ping', { enabled, confirmed: enabled });
    setNotice('claudePing', enabled ? 'Claude ping enabled for this account. It will check fresh allowances before sending.' : 'Claude ping is off. No future automatic requests will be sent.');
  } catch (error) { setNotice('claudePing', typeof error === 'string' ? error : 'Claude ping could not be changed.'); }
  setupBusy = false; render();
}
async function toggleClaude() {
  setupBusy = true; notice = null; render();
  try { state = await invoke<Dashboard>('set_claude_enabled', { enabled: !state.claudeEnabled }); }
  catch (error) { setNotice('claudeFeed', typeof error === 'string' ? error : 'Claude setup could not be changed. Your existing settings were preserved.'); }
  setupBusy = false; render();
}
async function setupOpenRouter(connect: boolean) {
  setupBusy = true; notice = null; render();
  try { state = await invoke<Dashboard>(connect ? 'connect_openrouter' : 'disconnect_openrouter'); }
  catch (error) { setNotice('openrouter', typeof error === 'string' ? error : 'OpenRouter setup could not finish.'); }
  setupBusy = false; render();
}
async function refresh() {
  state.refreshing = true; render('refresh');
  try { state = await invoke<Dashboard>('refresh_dashboard'); appError = ''; if (page === 'usage') refreshUsage(); }
  catch { state.refreshing = false; appError = collectorUnavailable; }
  render('refresh');
}
function renderReadings() {
  if (!root.matches(':active')) render('refresh');
}
bindActions();
render();
async function start() {
  if (!isTauri()) {
    appError = 'Open the installed desktop application to connect to your accounts. Browser previews cannot read account data.';
    render(); return;
  }
  try {
    // Updates arrive many times per refresh and with each Claude feed post. The Usage log
    // queries again once, when a refresh finishes.
    await listen<Dashboard>('dashboard-updated', event => {
      const finished = state.refreshing && !event.payload.refreshing;
      state = event.payload; appError = '';
      if (page === 'usage' && finished) refreshUsage();
      renderReadings();
    });
    appVersion = await getVersion().catch(() => '');
    state = await invoke<Dashboard>('get_dashboard');
    appError = '';
    if (!started && state.needsSetup) page = 'connections';
    started = true; render();
  } catch { appError = collectorUnavailable; render(); }
}
void start();
setInterval(() => { if (!document.hidden) renderReadings(); }, 30_000);
