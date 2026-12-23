<script setup lang="ts">
import { computed, onBeforeUnmount, onMounted, reactive, ref } from 'vue'
import type { Api } from '../api'
import { format, t } from '../i18n'
import { comboFromEvent } from '../shortcut'
import type { SettingsView, SpeechProgress, SpeechStatus } from '../types'
import Kbd from './Kbd.vue'
import SelectMenu from './SelectMenu.vue'
import SwitchRow from './SwitchRow.vue'

// Settings, Voice: the talk shortcut, who turns speech into text, spoken answers.
const props = defineProps<{
  api: Pick<Api, 'speechStatus' | 'speechInstall' | 'speechCancel' | 'speechRemove' | 'onSpeech'>
  view: SettingsView
}>()
const emit = defineEmits<{ set: [Record<string, unknown>] }>()
const s = computed(() => props.view.settings)
const recording = ref(false)
const speech = ref<SpeechStatus | null>(null)
const progress = reactive<Record<string, number>>({})
const problem = ref('')
let gone = false
let stop: (() => void) | undefined

// The next key combination becomes the talk shortcut; the backend checks it.
function onKey(e: KeyboardEvent) {
  if (!recording.value) return
  e.preventDefault()
  e.stopPropagation()
  if (e.key === 'Escape') {
    recording.value = false
    return
  }
  const combo = comboFromEvent(e)
  if (!combo) return
  recording.value = false
  emit('set', { talk_shortcut: combo })
}

const ready = (m: string) => speech.value?.models.some(([id, ok]) => id === m && ok) ?? false
const downloaded = computed(() => props.view.speech_models.filter(ready))
const source = computed(() => (s.value.stt === '' ? 'default' : s.value.stt === 'whisper-local' ? 'whisper' : 'model'))
const sources = computed(() => {
  const none = !downloaded.value.length && source.value !== 'model'
  return [
    { id: 'default', label: t('stt.default') },
    { id: 'model', label: t('stt.local_model'), disabled: none, hint: none ? t('stt.local_model.none') : undefined },
    { id: 'whisper', label: t('stt.whisper'), hint: t('stt.whisper.hint') },
  ]
})
function setSource(v: string) {
  if (v !== source.value) emit('set', { stt: v === 'default' ? '' : v === 'whisper' ? 'whisper-local' : (downloaded.value[0] ?? '') })
}
/** "nl" as "Nederlands": people look for their language in their language. */
function languageName(code: string): string {
  if (!code) return t('stt.language.auto')
  const name = new Intl.DisplayNames([code], { type: 'language' }).of(code) ?? code
  return name[0]!.toLocaleUpperCase(code) + name.slice(1)
}
const languages = computed(() => props.view.stt_languages.map((id) => ({ id, label: languageName(id) })))

async function refresh() {
  try {
    speech.value = await props.api.speechStatus()
  } catch (e) {
    problem.value = String(e)
  }
}
async function download(model: string) {
  problem.value = ''
  progress[model] = 0
  try {
    await props.api.speechInstall(model)
  } catch (e) {
    delete progress[model]
    problem.value = String(e)
  }
}
async function remove(model: string) {
  problem.value = ''
  try {
    await props.api.speechRemove(model)
  } catch (e) {
    problem.value = String(e)
  }
  await refresh()
}
function onSpeech(p: SpeechProgress) {
  if (p.state === 'progress') {
    progress[p.model] = p.fraction
    return
  }
  delete progress[p.model]
  if (p.state === 'error') problem.value = p.detail
  void refresh()
}
const state = (id: string) =>
  id in progress ? format('stt.progress', { p: Math.round(progress[id]! * 100) }) : t(s.value.stt === id ? 'stt.used' : ready(id) ? 'stt.ready' : 'stt.missing')

onMounted(async () => {
  window.addEventListener('keydown', onKey, true)
  void refresh()
  const off = await props.api.onSpeech(onSpeech)
  if (gone) off()
  else stop = off
})
onBeforeUnmount(() => {
  gone = true
  window.removeEventListener('keydown', onKey, true)
  stop?.()
})
</script>

<template>
  <div class="fld">
    <span class="lb">{{ t('voice.talk_key') }}</span>
    <div class="rowf wraps">
      <span data-testid="talk-key"><Kbd :keys="view.talk_display" /></span>
      <button type="button" class="btn" data-testid="record" :aria-pressed="recording" @click="recording = !recording" @blur="recording = false">{{ t(recording ? 'voice.recording' : 'voice.record') }}</button>
      <button v-if="s.talk_shortcut !== view.default_talk" type="button" class="btn quiet" data-testid="talk-reset" @click="emit('set', { talk_shortcut: view.default_talk })">{{ t('voice.reset') }}</button>
    </div>
    <p v-if="view.hotkey.state === 'failed'" class="err" role="alert">{{ format('talk.failed', { detail: view.hotkey.detail }) }}</p>
    <p v-else-if="view.hotkey.state === 'wayland'" class="mute sm gap-ts">{{ t('talk.wayland') }}</p>
    <p v-if="view.layouts > 1" class="mute sm gap-ts">{{ t('voice.layouts') }}</p>
  </div>
  <div class="fld">
    <span class="lb">{{ t('stt.title') }}</span>
    <SelectMenu data-testid="stt" :name="t('stt.title')" :options="sources" :model-value="source" @update:model-value="setSource" />
    <p class="mute sm gap-ts" data-testid="stt-note">{{ t(view.voice_local ? 'stt.local.note' : 'stt.cloud.note') }}</p>
  </div>
  <div class="fld">
    <span class="lb">{{ t('stt.language') }}</span>
    <SelectMenu data-testid="stt-language" :name="t('stt.language')" :options="languages" :model-value="s.stt_language" @update:model-value="(v) => emit('set', { stt_language: v })" />
  </div>
  <div class="grp panel">
    <SwitchRow data-testid="speak" :on="s.voice_on" :label="t('voice.speak')" :hint="t('voice.speak.hint')" @toggle="(v) => emit('set', { voice_on: v })" />
    <div v-if="s.voice_on" class="opt">
      <label for="rate">{{ t('voice.rate') }}</label>
      <input id="rate" class="range grow" type="range" min="0.1" max="1" step="0.05" :value="s.voice_rate" @change="emit('set', { voice_rate: Number(($event.target as HTMLInputElement).value) })" />
    </div>
  </div>
  <h2 class="grph">{{ t('stt.models') }}</h2>
  <p v-if="speech?.runtime.state === 'unavailable'" class="mute sm">{{ t('stt.unavailable') }}</p>
  <template v-else>
    <p class="mute sm">{{ t(speech?.runtime.state === 'needs-runtime' ? 'stt.needs_runtime' : 'stt.models.hint') }}</p>
    <ul v-if="speech" class="grp panel gap-tm" data-testid="speech-models">
      <li v-for="[id] in speech.models" :key="id" class="opt" :data-model="id">
        <span class="grow">{{ id }}<small>{{ state(id) }}</small></span>
        <button v-if="id in progress" type="button" class="btn" data-action="cancel" @click="api.speechCancel()">{{ t('stt.cancel') }}</button>
        <button v-else-if="!ready(id)" type="button" class="btn" data-action="download" @click="download(id)">{{ t('stt.download') }}</button>
        <template v-else>
          <button v-if="s.stt !== id" type="button" class="btn" data-action="use" @click="emit('set', { stt: id })">{{ t('stt.use') }}</button>
          <button type="button" class="btn quiet" data-action="remove" @click="remove(id)">{{ t('stt.remove') }}</button>
        </template>
      </li>
    </ul>
  </template>
  <p v-if="problem" class="err" role="alert">{{ problem }}</p>
  <p class="mute sm gap-tm">{{ t('stt.restart') }} {{ format('voice.mic', { name: view.mic }) }}</p>
</template>
