<script setup lang="ts">
import { computed, ref } from 'vue'
import type { Api } from '../api'
import { format, t } from '../i18n'
import type { BrainStatus, SettingsView } from '../types'
import Icon from './Icon.vue'
import KeyField from './KeyField.vue'
import ShareFacts from './ShareFacts.vue'

// What stands between the user and a request, with the thing that fixes it:
// a key, a brain that answers, or the consent for who receives the screen.
const props = defineProps<{
  gate: 'key' | 'brain' | 'consent'
  api: Pick<Api, 'keySet' | 'keyCheck' | 'openKeyPage' | 'acceptConsent'>
  view: SettingsView
  brain: BrainStatus
  retrying?: '' | 'busy' | 'failed'
}>()
const emit = defineEmits<{ settings: [tab: 'model' | 'control']; accepted: [SettingsView]; saved: []; retry: [] }>()
const provider = computed(() => props.view.providers.find((p) => p.id === props.view.settings.provider)!)
const nobody = computed(() => !props.view.recipients.length)
const own = computed(() => props.view.settings.auto_start_brain)
const details = ref(false)
const problem = ref('')

async function accept() {
  problem.value = ''
  try {
    emit('accepted', await props.api.acceptConsent())
  } catch (e) {
    problem.value = String(e)
  }
}
</script>

<template>
  <div class="panel need" :data-testid="'gate-' + gate">
    <template v-if="gate === 'key'">
      <h1>{{ t('gate.key.title') }}</h1>
      <p class="mute">{{ format('gate.key.text', { name: provider.name }) }}</p>
      <KeyField class="gap-t" :api="api" :provider="provider" :saved="false" :button="t('key.save')" @saved="emit('saved')" />
    </template>
    <template v-else-if="gate === 'brain'">
      <h1>{{ t('gate.brain.title') }}</h1>
      <p class="mute">{{ t(own ? 'gate.brain.text' : 'gate.brain.text.own') }}</p>
      <div class="rowf gap-t">
        <button type="button" class="btn pri" data-testid="retry" :aria-disabled="retrying === 'busy'" @click="retrying !== 'busy' && emit('retry')">{{ t(retrying === 'busy' ? 'brain.checking' : 'brain.retry') }}</button>
        <button v-if="!own" type="button" class="btn" @click="emit('settings', 'control')">{{ t('gate.brain.settings') }}</button>
      </div>
      <p v-if="retrying === 'failed'" class="err" role="alert">{{ t('brain.still') }}</p>
      <div v-if="brain.state === 'disconnected'" class="log gap-ts">
        <button type="button" :aria-expanded="details" data-testid="tech" @click="details = !details"><Icon name="chevron-right" :size="14" />{{ t('tech.title') }}</button>
        <dl v-if="details" class="tech"><div><dt>{{ t('tech.problem') }}</dt><dd>{{ brain.detail }}</dd></div></dl>
      </div>
    </template>
    <template v-else>
      <h1>{{ view.own_brain ? t('gate.consent.own') : nobody ? t('gate.consent.local') : format('gate.consent.title', { name: view.recipients.join(', ') }) }}</h1>
      <p class="mute">{{ view.own_brain ? t('share.nothing_yet') : nobody ? format('gate.consent.local.text', { name: provider.name }) : view.settings.consent_given ? format('gate.consent.switched', { name: provider.name }) : t('share.nothing_yet') }}</p>
      <ShareFacts :view="view" />
      <p v-if="problem" class="err" role="alert">{{ problem }}</p>
      <div class="rowf gap-t">
        <button type="button" class="btn pri" data-testid="accept" @click="accept">{{ t('share.agree') }}</button>
        <button type="button" class="btn quiet" @click="emit('settings', 'model')">{{ t('gate.change_model') }}</button>
      </div>
    </template>
  </div>
  <div v-if="gate === 'key'" class="sec">
    <h2>{{ t('gate.other.title') }}</h2>
    <p class="mute">{{ t('gate.other.text') }}</p>
    <button type="button" class="btn gap-tm" data-testid="change-model" @click="emit('settings', 'model')">{{ t('gate.change_model') }}</button>
  </div>
</template>
