<script setup lang="ts">
import { computed, nextTick, onMounted, ref, watch } from 'vue'
import type { Api } from '../api'
import { appLabel } from '../apps'
import { dayLabel } from '../history'
import { format, t } from '../i18n'
import type { BrainStatus, HistoryEntry, ModeName, OverlayModel, SettingsView, SettingsTab } from '../types'
import FreefallMark from './FreefallMark.vue'
import GatePanel from './GatePanel.vue'
import Icon from './Icon.vue'
import RequestBox from './RequestBox.vue'
import TaskResult from './TaskResult.vue'

// Home in two layouts. One box: the request box on top, the last task under it.
// Conversation: requests and answers stack up, the box stays at the bottom.
const props = defineProps<{
  api: Api
  view: SettingsView
  brain: BrainStatus
  modes: ModeName[]
  gated: ModeName[]
  gate: 'key' | 'brain' | 'consent' | null
  /** Oldest first: this run's tasks, and in a conversation the stored ones too. */
  tasks: HistoryEntry[]
  /** The uid of this run's newest task. */
  latest: string | null
  /** Asked for, not started yet: the brain may still be starting. */
  pending: { text: string; mode: ModeName; app: string | null } | null
  live: OverlayModel | null
  error: { key: string; detail: string | null } | null
  /** The user's own draft was moved aside for other words. */
  aside: boolean
  retrying: '' | 'busy' | 'failed'
}>()
const text = defineModel<string>('text', { required: true })
const mode = defineModel<ModeName>('mode', { required: true })
const app = defineModel<string>('app', { required: true })
const emit = defineEmits<{
  ask: [string]; stop: [string]; again: [HistoryEntry]; act: [HistoryEntry]; error: [string, string | null]
  settings: [SettingsTab]; accepted: [SettingsView]; saved: []; retry: []; history: []; drop: []; fill: [string]; restore: []; locked: []
}>()
const SHOWN = 30

const box = ref<InstanceType<typeof RequestBox>>()
const page = ref<HTMLElement>()
const talks = computed(() => props.view.settings.home_layout === 'conversation')
const provider = computed(() => props.view.providers.find((p) => p.id === props.view.settings.provider))
const scripted = computed(() => provider.value?.vendor === 'fake')
const last = computed(() => props.tasks.find((e) => e.uid === props.latest) ?? null)
const shown = computed(() => props.tasks.slice(-SHOWN))
const waiting = computed<HistoryEntry | null>(() =>
  props.pending === null ? null : { uid: 'pending', ...props.pending, state: 'running', started_ms: Date.now(), lines: [], error: null },
)
const suggestions = computed(() => [
  { icon: 'notebook-pen' as const, text: t(navigator.userAgent.includes('Windows') ? 'try.write.windows' : 'try.write') },
  { icon: 'folder-search' as const, text: t('try.find') },
  { icon: 'globe' as const, text: t('try.show') },
])
const who = computed(() => {
  if (props.view.own_brain) return t('who.own')
  const name = props.view.recipients.join(', ')
  if (!name) return t('who.nobody')
  return app.value ? format('who.app', { name, app: appLabel(app.value) }) : format('who.screen', { name })
})
const day = (i: number) => {
  const label = dayLabel(shown.value[i]!.started_ms)
  return i && dayLabel(shown.value[i - 1]!.started_ms) === label ? '' : label
}
const dayText = (d: string) => (d === 'today' || d === 'yesterday' ? t('history.' + d) : d)

function suggest(s: string) {
  emit('fill', s)
  box.value?.focus()
}
/** New words at the end stay in view, unless the user has scrolled up to read. */
async function follow(force = false) {
  const el = page.value
  if (!talks.value || !el) return
  const near = el.scrollHeight - el.scrollTop - el.clientHeight < 80
  await nextTick()
  if (near || force) el.scrollTop = el.scrollHeight
}
watch(() => [props.tasks, props.live?.say], () => follow(), { deep: false })
watch(() => [props.pending, props.latest, talks.value], () => follow(true))
onMounted(() => follow(true))
defineExpose({ focus: () => box.value?.focus(), chooseApp: () => box.value?.chooseApp() })
</script>

<template>
  <div ref="page" class="body">
    <div class="col" :class="{ talks: talks && !gate }">
      <GatePanel
        v-if="gate" :gate="gate" :api="api" :view="view" :brain="brain" :retrying="retrying" @settings="(s) => emit('settings', s)"
        @accepted="(v) => emit('accepted', v)" @saved="emit('saved')" @retry="emit('retry')"
      />
      <!-- A task that already runs goes on, and can be stopped, whatever stands before the next one. -->
      <div v-if="gate && last?.state === 'running'" class="sec">
        <h2 class="sech">{{ t('home.now') }}</h2>
        <TaskResult class="panel res" :entry="last" :live="live" title @stop="emit('stop', last.uid)" />
      </div>
      <template v-if="!gate && talks">
        <button v-if="tasks.length > SHOWN" type="button" class="btn quiet" @click="emit('history')">{{ t('talks.older') }}</button>
        <template v-for="(e, i) in shown" :key="e.uid">
          <p v-if="day(i)" class="day">{{ dayText(day(i)) }}</p>
          <p class="me" data-testid="me">{{ e.text || t('history.voice') }}</p>
          <div class="bot">
            <FreefallMark :size="24" />
            <TaskResult
              :entry="e" :live="live" :brief="e.uid !== latest" :can-act="!scripted" can-run
              @stop="emit('stop', e.uid)" @again="emit('again', e)" @act="emit('act', e)" @settings="(s) => emit('settings', s)"
            />
          </div>
        </template>
        <template v-if="waiting">
          <p class="me">{{ waiting.text }}</p>
          <div class="bot"><FreefallMark :size="24" /><TaskResult :entry="waiting" starting @stop="emit('drop')" /></div>
        </template>
        <div v-if="!tasks.length && !waiting" class="bot">
          <FreefallMark :size="24" />
          <div>
            <h1>{{ t('talks.title') }}</h1>
            <p class="lede">{{ t('talks.text') }}</p>
            <div class="panel sug gap-t"><button v-for="s in suggestions" :key="s.text" type="button" data-testid="try" @click="suggest(s.text)"><Icon :name="s.icon" :size="18" /><span class="grow">{{ s.text }}</span></button></div>
          </div>
        </div>
      </template>
      <template v-else-if="!gate">
        <RequestBox
          ref="box" v-model:text="text" v-model:mode="mode" v-model:app="app" big :api="api" :view="view" :modes="modes" :gated="gated"
          :scripted="scripted" :listening="live?.state === 'listening'" :pending="pending !== null" :error="error"
          @submit="(v) => emit('ask', v)" @error="(k, d) => emit('error', k, d)" :aside="aside" @restore="emit('restore')" @voice="emit('settings', 'voice')" @locked="emit('locked')"
        />
        <div v-if="waiting || last" class="sec">
          <h2 class="sech">{{ t(waiting || last?.state === 'running' ? 'home.now' : 'home.last') }}</h2>
          <TaskResult v-if="waiting" class="panel res" :entry="waiting" title starting @stop="emit('drop')" />
          <TaskResult
            v-else-if="last" class="panel res" :key="last.uid" :entry="last" :live="live" title can-run :can-act="!scripted"
            @stop="emit('stop', last.uid)" @again="emit('again', last)" @act="emit('act', last)" @settings="(s) => emit('settings', s)"
          />
        </div>
        <div v-else class="sec">
          <h2 class="sech">{{ t('home.try') }}</h2>
          <div class="panel sug"><button v-for="s in suggestions" :key="s.text" type="button" data-testid="try" @click="suggest(s.text)"><Icon :name="s.icon" :size="18" /><span class="grow">{{ s.text }}</span></button></div>
        </div>
      </template>
    </div>
  </div>
  <template v-if="!gate">
    <div v-if="talks" class="dock">
      <div class="col">
        <RequestBox
          ref="box" v-model:text="text" v-model:mode="mode" v-model:app="app" :api="api" :view="view" :modes="modes" :gated="gated"
          :scripted="scripted" :listening="live?.state === 'listening'" :pending="pending !== null" :error="error"
          @submit="(v) => emit('ask', v)" @error="(k, d) => emit('error', k, d)" :aside="aside" @restore="emit('restore')" @voice="emit('settings', 'voice')" @locked="emit('locked')"
        />
        <div class="who"><button type="button" data-testid="who" :title="who" @click="emit('settings', 'privacy')"><Icon name="eye" /><span class="grow">{{ who }}</span><Icon name="chevron-right" /></button></div>
      </div>
    </div>
    <div v-else class="who"><button type="button" data-testid="who" :title="who" @click="emit('settings', 'privacy')"><span class="col"><Icon name="eye" /><span class="grow">{{ who }}</span><Icon name="chevron-right" /></span></button></div>
  </template>
</template>
