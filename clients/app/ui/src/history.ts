import { lang } from './i18n'
import type { HistoryEntry, TaskInfo } from './types'

export function filterEntries(entries: HistoryEntry[], query: string): HistoryEntry[] {
  const q = query.trim().toLowerCase()
  return q ? entries.filter((e) => e.text.toLowerCase().includes(q)) : entries
}

const midnight = (d: Date) => new Date(d.getFullYear(), d.getMonth(), d.getDate()).getTime()

/** 'today', 'yesterday', or the day itself ("Friday", then "Tuesday 3 November"). */
export function dayLabel(ms: number, now: Date = new Date(), locale: string = lang.value): string {
  const d = new Date(ms)
  const ago = Math.round((midnight(now) - midnight(d)) / 86_400_000)
  if (ago <= 0) return 'today'
  if (ago === 1) return 'yesterday'
  const l = locale === 'en' ? 'en-GB' : locale
  if (ago < 7) return new Intl.DateTimeFormat(l, { weekday: 'long' }).format(d)
  const year = d.getFullYear() === now.getFullYear() ? undefined : 'numeric'
  return new Intl.DateTimeFormat(l, { weekday: 'long', day: 'numeric', month: 'long', year }).format(d)
}

/** One group per day, in the order the entries come. */
export function groupEntries(entries: HistoryEntry[], now: Date = new Date(), locale?: string): [string, HistoryEntry[]][] {
  const groups = new Map<string, HistoryEntry[]>()
  for (const e of entries) {
    const label = dayLabel(e.started_ms, now, locale)
    groups.set(label, [...(groups.get(label) ?? []), e])
  }
  return [...groups]
}

export function clock(ms: number): string {
  return new Intl.DateTimeFormat(undefined, { hour: 'numeric', minute: '2-digit' }).format(new Date(ms))
}

/** The stored tasks, oldest first, with this run's live tasks on top of their stored copies. */
export function thread(stored: HistoryEntry[], live: (TaskInfo & { started_ms: number })[], run: number): HistoryEntry[] {
  const all = [...stored].reverse()
  for (const t of live) {
    const uid = `${run}-${t.id}`
    const i = all.findIndex((e) => e.uid === uid)
    const entry: HistoryEntry = {
      uid, text: t.text, mode: t.mode, app: t.app ?? null, state: t.state, lines: t.lines, error: t.error,
      started_ms: i >= 0 ? all[i]!.started_ms : t.started_ms,
    }
    if (i >= 0) all[i] = entry
    else all.push(entry)
  }
  return all
}
