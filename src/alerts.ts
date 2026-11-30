// Shared wording and markers for allowance alerts. The rules themselves live in
// src-tauri/src/forecast.rs (pace) and src-tauri/src/compact.rs (fallback); see issue #4.
export type Alert = 'warning' | 'critical' | 'surge';
export type AlertReason = 'low' | 'pace' | 'surge' | 'restricted';

export interface AlertFacts {
  alert: Alert | null;
  alertReason: AlertReason | null;
  runsOutAt: number | null;
  resetsAt: number | null;
  surgeRatio?: number | null;
  lowThreshold?: number | null;
}

export interface AlertThresholds {
  warningRemainingPercent: number;
  criticalRemainingPercent: number;
}
export const defaultAlertThresholds: AlertThresholds = { warningRemainingPercent: 20, criticalRemainingPercent: 5 };

export interface PaceFacts {
  unit: string;
  resetsAt: number | null;
  alert?: Alert | null;
  projectedRemainingPercent: number | null;
  targetPerDay: number | null;
  targetPerHour: number | null;
  underuseHint: boolean;
}

const paceNumber = new Intl.NumberFormat(undefined, { maximumSignificantDigits: 3 });
export function pacingSentence(forecast: PaceFacts | undefined, when: (seconds: number) => string) {
  if (!forecast || forecast.alert || forecast.resetsAt == null || forecast.targetPerDay == null || forecast.targetPerHour == null) return '';
  const day = paceNumber.format(forecast.targetPerDay);
  const hour = paceNumber.format(forecast.targetPerHour);
  const reset = when(forecast.resetsAt);
  if (forecast.unit === 'credits' || forecast.unit === 'USD') {
    if (forecast.targetPerDay <= 0) return '';
    return `~${day} ${forecast.unit}/day (~${hour}/hr) would use the balance by ${reset}.`;
  }
  if (!forecast.underuseHint || forecast.projectedRemainingPercent == null) return '';
  return `~${Math.round(forecast.projectedRemainingPercent)}% projected unused at the ${reset} reset. ~${day}%/day (~${hour}%/hr) would use the rest.`;
}

interface WindowForecast {
  provider: string; unit: string; windowId?: string | null;
  alert?: Alert | null; alertReason?: AlertReason | null; runsOutAt?: number | null; surgeRatio?: number | null;
  paceRunsOutAt?: number | null; paceLastsToReset?: boolean;
}

const bolt = '<svg viewBox="0 0 10 10" aria-hidden="true"><path d="M6 0L1 6h3l-1 4 5-6H5z" fill="currentColor"/></svg>';

// Symbols repeat what the colors say, for people who can't tell amber from red.
export function alertMark(alert: Alert | null) {
  if (!alert) return '';
  return `<span class="alert-mark ${alert}" aria-hidden="true">${alert === 'surge' ? bolt : alert === 'warning' ? '?' : '!'}</span>`;
}

export function alertSentence(facts: AlertFacts, when: (seconds: number) => string) {
  const { alert, alertReason, runsOutAt, resetsAt } = facts;
  if (!alert || alertReason === 'restricted') return '';
  if (alertReason === 'low') {
    const fallback = alert === 'critical' ? defaultAlertThresholds.criticalRemainingPercent : defaultAlertThresholds.warningRemainingPercent;
    return `Under ${facts.lowThreshold ?? fallback}% left.`;
  }
  const runsOut = runsOutAt == null ? 'runs out' : `runs out ${when(runsOutAt)}`;
  const reset = resetsAt == null ? 'the reset' : `the ${when(resetsAt)} reset`;
  if (alertReason === 'surge') {
    const ratio = facts.surgeRatio == null ? 'far above' : `at ${facts.surgeRatio.toFixed(1)}×`;
    return `Recent use is running ${ratio} this window's average. At that pace, it ${runsOut}, before ${reset}.`;
  }
  return `At this window's average pace, it ${runsOut}, ${alert === 'critical' ? 'well ' : ''}before ${reset}.`;
}

export function windowForecast<T extends WindowForecast>(provider: string, windowId: string | null, forecasts: T[]) {
  return forecasts.find(row => row.provider === provider && row.unit === 'percentage points' && (row.windowId ?? null) === windowId);
}

// The dashboard's version of compact.rs assess(): the window's forecast alert, a blocked window, or
// the remaining-percent fallback when no forecast covers it.
export function windowAlert(provider: string, windowId: string | null, remaining: number | null, resetsAt: number | null, restricted: boolean, forecasts: WindowForecast[], settings: AlertThresholds = defaultAlertThresholds): AlertFacts {
  const none: AlertFacts = { alert: null, alertReason: null, runsOutAt: null, resetsAt };
  if (restricted) return { ...none, alert: 'critical', alertReason: 'restricted' };
  if (remaining == null) return none;
  const forecast = windowForecast(provider, windowId, forecasts);
  const { criticalRemainingPercent, warningRemainingPercent } = settings;
  const alert = forecast ? forecast.alert : remaining < criticalRemainingPercent ? 'critical' : remaining < warningRemainingPercent ? 'warning' : null;
  if (!alert) return none;
  return { alert, alertReason: forecast ? forecast.alertReason ?? null : 'low', runsOutAt: forecast?.runsOutAt ?? null, resetsAt, surgeRatio: forecast?.surgeRatio ?? null,
    lowThreshold: alert === 'critical' ? criticalRemainingPercent : warningRemainingPercent };
}

// Time left at the window's average pace, the same pace behind the amber and red alerts, so the two
// can't disagree. forecast.rs leaves both fields empty until a tenth of the window has passed.
export function timeLeftSentence(provider: string, windowId: string | null, forecasts: WindowForecast[], now: number) {
  const forecast = windowForecast(provider, windowId, forecasts);
  if (!forecast) return '';
  if (forecast.paceLastsToReset) return 'Lasts to reset at this pace.';
  if (forecast.paceRunsOutAt == null) return '';
  const minutes = Math.round((forecast.paceRunsOutAt - now) / 60);
  if (minutes < 1) return 'Runs out within a minute at this pace.';
  const hours = Math.round(minutes / 60);
  const days = Math.round(minutes / 1440);
  const left = minutes < 60 ? `${minutes} min` : hours < 48 ? `${hours} ${hours === 1 ? 'hour' : 'hours'}` : `${days} days`;
  return `About ${left} left at this pace.`;
}
