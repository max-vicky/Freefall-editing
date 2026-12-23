<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import type { Api } from '../api'
import { format, t } from '../i18n'
import type { KeyVerdict, SettingsView } from '../types'
import { useProvider } from '../useProvider'
import Icon from './Icon.vue'
import KeyField from './KeyField.vue'
import ModelNotes from './ModelNotes.vue'
import ProviderMenu from './ProviderMenu.vue'

// Settings, Model: who plans the steps, its key, and which of its models.
const props = defineProps<{
  api: Pick<Api, 'settingsSet' | 'settingsGet' | 'chatgptCheck' | 'keySet' | 'keyCheck' | 'keyRemove' | 'openKeyPage'>
  view: SettingsView
}>()
const emit = defineEmits<{ changed: [SettingsView]; failed: [string] }>()
const { id, provider, waiting, checking, signIn, pick, recheck } = useProvider(props.api, () => props.view, (v) => emit('changed', v))
const limited = ref(false)
const saved = computed(() => !!provider.value?.key_account && props.view.model_ready)

/** What fails is said in the strip under the tabs, whichever control it was. */
async function attempt(f: () => Promise<unknown>) {
  try {
    await f()
  } catch (e) {
    emit('failed', String(e))
  }
}
const choose = (p: string) => {
  limited.value = false
  return attempt(() => pick(p))
}
async function keySaved(verdict: KeyVerdict) {
  limited.value = verdict === 'limited'
  await attempt(async () => emit('changed', await props.api.settingsGet()))
}
const remove = () =>
  attempt(async () => {
    limited.value = false
    await props.api.keyRemove(provider.value!.key_account!)
    emit('changed', await props.api.settingsGet())
  })
const setModel = (e: Event) => attempt(async () => emit('changed', await props.api.settingsSet({ model: (e.target as HTMLInputElement).value.trim() })))
onMounted(() => {
  if (id.value === 'chatgpt') void recheck()
})
</script>

<template>
  <div class="fld">
    <span class="lb">{{ t('models.provider') }}</span>
    <ProviderMenu :providers="view.providers" :model-value="id" @update:model-value="choose" />
  </div>
  <div class="fld">
    <template v-if="provider?.key_account">
      <template v-if="saved">
        <span class="lb">{{ format('key.label', { name: provider.name }) }}</span>
        <div class="saved" data-testid="key-saved">
          <Icon name="lock" /><span>{{ t('key.saved') }}</span>
          <button type="button" class="btn" data-testid="key-remove" @click="remove">{{ t('key.remove') }}</button>
        </div>
        <p v-if="limited" class="mute sm" role="status">{{ format('key.limited', { name: provider.name }) }}</p>
      </template>
      <KeyField v-else :api="api" :provider="provider" :saved="false" :button="t('key.save')" @saved="keySaved" />
    </template>
    <ModelNotes v-else :id="id" :sign-in="signIn" :checking="checking" @recheck="attempt(recheck)" />
  </div>
  <div v-if="provider && !waiting && provider.vendor !== 'fake'" class="fld">
    <label class="lb" for="model">{{ t('models.model') }}</label>
    <input id="model" class="in" type="text" maxlength="100" spellcheck="false" :value="view.settings.model" :placeholder="provider.default_model" @change="setModel" />
    <p class="mute sm gap-ts">{{ t('models.model.hint') }}</p>
  </div>
</template>
