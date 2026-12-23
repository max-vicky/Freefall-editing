<script setup lang="ts">
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { api as realApi, asAppError, type Api } from './api'
import HistoryView from './components/HistoryView.vue'
import HomeView from './components/HomeView.vue'
import OnboardingView from './components/OnboardingView.vue'
import SettingsPage from './components/SettingsView.vue'
import TitleBar from './components/TitleBar.vue'
import { thread } from './history'
import { langFromLocale, setLang, t } from './i18n'
import type { AppError, BrainStatus, HistoryEntry, ModeName, OverlayModel, SettingsTab, SettingsView, TaskInfo } from './types'

// The API is injectable so the tests run without Tauri.
const props = withDefaults(defineProps<{ api?: Api }>(), { api: () => realApi })

type Page = 'home' | 'history' | 'settings'
type LiveTask = TaskInfo & { started_ms: number }
const page = ref<Page>('home')
/** Where the back button of History goes: Settings links to it too. */
const before = ref<Page>('home')
const tab = ref<SettingsTab>('model')
const onboarding = ref(false)
const loaded = ref(false)

const modes = ref<ModeName[]>(['dry-run', 'background', 'guide', 'drive'])
const run = ref(0)
const brain = ref<BrainStatus>({ state: 'checking' })
const view = ref<SettingsView | null>(null)
const stored = ref<HistoryEntry[]>([])
const live = ref<LiveTask[]>([])
const overlay = ref<OverlayModel | null>(null)

// The request being written. It survives a look at Settings or a refusal.
const text = ref('')
const mode = ref<ModeName>('dry-run')
const app = ref('')
const pending = ref<{ text: string; mode: ModeName; app: string | null } | null>(null)
const error = ref<{ key: string; detail: string | null } | null>(null)

const home = ref<InstanceType<typeof HomeView>>()
const unlisten: Array<() => void> = []
let gone = false

const scripted = computed(() => view.value?.providers.find((p) => p.id === view.value?.settings.provider)?.vendor === 'fake')
// Drive is always listed, and usable only while the user allows it.
const gated = computed<ModeName[]>(() => (view.value?.settings.drive_consent ? [] : ['drive']))
const gate = computed<'key' | 'brain' | 'consent' | null>(() => {
  const v = view.value
  if (!v) return null
  if (!v.model_ready) return 'key'
  if (brain.value.state === 'disconnected') return 'brain'
  return v.consent_covered ? null : 'consent'
})
const uid = (t: TaskInfo) => `${run.value}-${t.id}`
const tasks = computed(() => thread(stored.value, live.value, run.value))
const latest = computed(() => {
  const newest = live.value[live.value.length - 1]
  if (newest) return uid(newest)
  return view.value?.settings.home_layout === 'conversation' ? (stored.value[0]?.uid ?? null) : null
})

function upsert(task: TaskInfo) {
  const i = live.value.findIndex((x) => x.id === task.id)
  if (i >= 0) live.value[i] = { ...task, started_ms: live.value[i]!.started_ms }
  else live.value.push({ ...task, started_ms: Date.now() })
}
function applyView(v: SettingsView) {
  view.value = v
  if (v.settings.language) setLang(v.settings.language)
  const acts = mode.value === 'background' || mode.value === 'drive'
  if ((mode.value === 'drive' && !v.settings.drive_consent) || (scripted.value && acts)) mode.value = 'dry-run'
}
async function loadSettings(tries = 1) {
  for (let i = 0; i < tries && !gone; i++) {
    try {
      applyView(await props.api.settingsGet())
      return
    } catch {
      await new Promise((r) => setTimeout(r, 150 * (i + 1)))
    }
  }
}

async function refused(e: AppError) {
  error.value = { key: 'error.' + e.code, detail: e.detail }
  // A missing key or consent has its own panel; the settings say which one.
  if (e.code === 'no_key' || e.code === 'consent') await loadSettings()
  if (e.code === 'pick_app') {
    await nextTick()
    home.value?.chooseApp()
  }
}
async function ask(words: string, m: ModeName, inApp: string | null, draft = false) {
  if (pending.value) return
  error.value = null
  pending.value = { text: words, mode: m, app: inApp }
  try {
    const id = await props.api.ask(words, m, inApp)
    if (draft && text.value.trim() === words) text.value = ''
    // The first event may still be on its way.
    if (!live.value.some((x) => x.id === id)) upsert({ id, text: words, mode: m, app: inApp, state: 'running', lines: [], error: null })
  } catch (e) {
    await refused(asAppError(e))
  } finally {
    pending.value = null
  }
}
function again(e: HistoryEntry) {
  page.value = 'home'
  void ask(e.text, e.mode as ModeName, e.app)
}
/** A plan that looked right, now for real. Background needs one app to work in. */
async function act(e: HistoryEntry) {
  page.value = 'home'
  mode.value = 'background'
  const inApp = e.app || app.value
  if (inApp) {
    app.value = inApp
    void ask(e.text, 'background', inApp)
    return
  }
  text.value = e.text
  await nextTick()
  home.value?.chooseApp()
}
function stop(id: string) {
  const task = live.value.find((x) => uid(x) === id)
  if (task) void props.api.stopTask(task.id)
}
async function retry() {
  brain.value = { state: 'checking' }
  try {
    brain.value = await props.api.brainStatus(true)
  } catch (e) {
    brain.value = { state: 'disconnected', detail: asAppError(e).detail ?? String(e) }
  }
}
function settings(to: SettingsTab) {
  tab.value = to
  page.value = 'settings'
}
function open(p: 'history' | 'settings') {
  before.value = page.value
  if (p === 'settings') settings('model')
  else page.value = p
}
async function loadHistory() {
  try {
    stored.value = await props.api.historyList()
  } catch {
    stored.value = []
  }
}
async function cleared() {
  live.value = live.value.filter((x) => x.state === 'running')
  await loadHistory()
}
async function setup() {
  try {
    await props.api.onboarding('restart')
    onboarding.value = true
  } catch (e) {
    error.value = { key: 'error.generic', detail: String(e) }
  }
}
function setupDone(sample: boolean) {
  onboarding.value = false
  page.value = 'home'
  void loadSettings()
  if (sample) void ask(t(navigator.userAgent.includes('Windows') ? 'try.write.windows' : 'try.write'), 'dry-run', null)
}

// The talk key uses the mode and app chosen here.
watch([mode, app], () => void props.api.setContext(mode.value, app.value || null))
watch([text, mode, app], () => (error.value = null))
/** The window was opened to ask for something: be ready to type. */
function focused() {
  if (document.activeElement === document.body) home.value?.focus()
}
// Tab that comes round again also gives the window focus; the next button is its place, not the box.
let tabbed = 0
const onTab = (e: KeyboardEvent) => void (e.key === 'Tab' && (tabbed = Date.now()))
const opened = () => void (Date.now() - tabbed > 300 && focused())
watch([page, onboarding, gate, loaded], () => void nextTick(focused))

async function hear(...subscriptions: Promise<() => void>[]) {
  for (const s of subscriptions) {
    try {
      const off = await s
      if (gone) off()
      else unlisten.push(off)
    } catch {
      // A listener can race the start of the window; the state below still loads.
    }
  }
}
onMounted(async () => {
  addEventListener('focus', opened)
  addEventListener('keydown', onTab)
  await hear(
    props.api.onTask(upsert),
    props.api.onBrain((s) => {
      brain.value = s
      void loadSettings()
    }),
    props.api.onOverlay((m) => (overlay.value = m)),
    props.api.onTalkRefused((e) => {
      if (onboarding.value) return
      page.value = 'home'
      void refused(e)
    }),
  )
  // The webview's language is the display language of the system.
  for (let i = 0; i < 6 && !gone; i++) {
    try {
      const boot = await props.api.boot(navigator.language)
      setLang(boot.lang ?? langFromLocale(navigator.language))
      modes.value = boot.modes
      brain.value = boot.brain
      run.value = boot.run
      break
    } catch {
      await new Promise((r) => setTimeout(r, 150 * (i + 1)))
    }
  }
  try {
    for (const x of await props.api.listTasks()) if (!live.value.some((l) => l.id === x.id)) upsert(x)
  } catch {
    // None to show.
  }
  await loadHistory()
  await loadSettings(6)
  onboarding.value = !!view.value && !view.value.settings.onboarded
  loaded.value = true
})
onBeforeUnmount(() => {
  gone = true
  removeEventListener('focus', opened)
  removeEventListener('keydown', onTab)
  unlisten.forEach((f) => f())
})
</script>

<template>
  <OnboardingView v-if="onboarding && view" :api="props.api" :view="view" @settings="applyView" @finished="setupDone" />
  <main v-else class="win">
    <template v-if="!loaded || !view">
      <TitleBar :api="props.api" @go="open" />
      <div v-if="loaded" class="body"><p class="err" role="alert">{{ t('error.settings') }}</p></div>
    </template>
    <HistoryView
      v-else-if="page === 'history'" :api="props.api" :can-run="!gate" :can-act="!scripted" @back="page = before" @again="again" @act="act"
      @settings="settings('model')" @cleared="cleared"
    />
    <SettingsPage
      v-else-if="page === 'settings'" v-model:tab="tab" :api="props.api" :view="view" @changed="applyView" @back="page = 'home'"
      @history="open('history')" @setup="setup"
    />
    <template v-else>
      <TitleBar :api="props.api" @go="open" />
      <HomeView
        ref="home" v-model:text="text" v-model:mode="mode" v-model:app="app" :api="props.api" :view="view" :brain="brain" :modes="modes"
        :gated="gated" :gate="gate" :tasks="tasks" :latest="latest" :pending="pending" :live="overlay" :error="error"
        @ask="(v) => ask(v, mode, app || null, true)" @stop="stop" @again="again" @act="act" @error="(key, detail) => refused({ code: key.replace('error.', '') as AppError['code'], detail })"
        @settings="settings" @accepted="applyView" @saved="loadSettings()" @retry="retry" @history="open('history')"
      />
    </template>
  </main>
</template>
