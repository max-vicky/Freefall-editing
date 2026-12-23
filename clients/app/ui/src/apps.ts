import type { AppEntry } from './types'

// The backend names an app by its program ("msedge"). People know the other name.
const KNOWN: Record<string, string> = {
  chrome: 'Google Chrome', msedge: 'Microsoft Edge', firefox: 'Firefox', explorer: 'File Explorer', code: 'Visual Studio Code',
  winword: 'Microsoft Word', excel: 'Microsoft Excel', powerpnt: 'Microsoft PowerPoint', outlook: 'Microsoft Outlook', olk: 'Outlook',
  'ms-teams': 'Microsoft Teams', onenote: 'OneNote', windowsterminal: 'Windows Terminal', cmd: 'Command Prompt',
  powershell: 'Windows PowerShell', pwsh: 'PowerShell', mspaint: 'Paint', calculatorapp: 'Calculator', charmap: 'Character Map',
  mstsc: 'Remote Desktop Connection', taskmgr: 'Task Manager', vlc: 'VLC media player', googledrivefs: 'Google Drive',
  systemsettings: 'Settings', gedit: 'Text Editor', nautilus: 'Files', 'gnome-terminal-server': 'Terminal',
}

export function appLabel(name: string): string {
  const stem = name.replace(/\.exe$/i, '')
  const known = KNOWN[stem.toLowerCase()]
  if (known) return known
  // "notepad" is a program name; "Zoom Workplace" already is a title.
  return stem && stem === stem.toLowerCase() ? stem[0]!.toUpperCase() + stem.slice(1) : stem
}

export interface AppChoice {
  /** What the backend matches on. */
  name: string
  label: string
}

/** One row per program, by the name people know. */
export function appChoices(entries: AppEntry[]): AppChoice[] {
  const names = [...new Set(entries.map((a) => a.name).filter((n) => n.trim()))]
  return names.map((name) => ({ name, label: appLabel(name) })).sort((a, b) => a.label.localeCompare(b.label))
}

export function filterApps(apps: AppChoice[], query: string): AppChoice[] {
  const q = query.trim().toLowerCase()
  return q ? apps.filter((a) => a.label.toLowerCase().includes(q) || a.name.toLowerCase().includes(q)) : apps
}
