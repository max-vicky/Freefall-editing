<script setup lang="ts">
import { computed, nextTick, ref, watch } from 'vue'
import type { Api } from '../api'
import { format, t } from '../i18n'
import { bare, keyTypo } from '../providers'
import type { KeyVerdict, Provider } from '../types'

// One key field, for the chosen provider. The provider is asked whether the key
// works before it is saved. A typed key lives here only until then; a stored
// key is never read back.
const props = defineProps<{
  api: Pick<Api, 'keySet' | 'keyCheck' | 'openKeyPage'>
  provider: Provider
  saved: boolean
  /** The words of a button beside the field; without it the page has its own and acts on `submit`. */
  button?: string
}>()
const emit = defineEmits<{ saved: [limited: boolean]; submit: [force: boolean] }>()
const value = ref('')
const busy = ref(false)
const problem = ref('')
const canForce = ref(false)
const works = ref(false)
const field = ref<HTMLInputElement>()
const label = computed(() => format('key.label', { name: props.provider.name }))

watch(() => props.provider.id, () => { value.value = ''; problem.value = ''; canForce.value = false })
watch(value, () => { problem.value = ''; canForce.value = false })

const submit = (force = false) => (props.button ? void save(force) : emit('submit', force))
function stop(message: string) {
  problem.value = message
  // The field takes the focus again once it is no longer busy.
  void nextTick(() => field.value?.focus())
}
/** True when the key is stored. `force` keeps one the provider could not be asked about. */
async function save(force = false): Promise<boolean> {
  const p = props.provider
  if (busy.value || !p.key_account) return false
  const typo = keyTypo(value.value)
  if (typo) {
    stop(format('key.' + typo, { name: p.name }))
    return false
  }
  const key = value.value.trim()
  busy.value = true
  problem.value = ''
  canForce.value = false
  if (!force) works.value = false
  let verdict: KeyVerdict = 'not-verified'
  try {
    if (!force) {
      try {
        verdict = await props.api.keyCheck(p.key_account, key)
      } catch (e) {
        canForce.value = props.provider.id === p.id
        if (canForce.value) stop(format('key.check_failed', { why: String(e) }))
        return false
      }
      if (props.provider.id !== p.id) return false
      if (verdict === 'refused') {
        stop(format('key.refused', { name: p.name }))
        return false
      }
      works.value = verdict === 'limited'
      if (verdict === 'limited' || verdict === 'unreachable' || verdict === 'not-verified') {
        canForce.value = true
        stop(format('key.' + verdict.replace('-', '_'), { name: p.name }))
        return false
      }
    }
    await props.api.keySet(p.key_account, key)
    value.value = ''
    emit('saved', force && works.value)
    return true
  } catch (e) {
    stop(format('key.not_saved', { why: String(e) }))
    return false
  } finally {
    busy.value = false
  }
}
async function openPage() {
  try {
    await props.api.openKeyPage(props.provider.id)
  } catch {
    problem.value = format('key.page_failed', { page: bare(props.provider.key_page ?? '') })
  }
}
defineExpose({ save, busy, filled: computed(() => !!value.value.trim()), focus: () => field.value?.focus() })
</script>

<template>
  <div class="key">
    <label class="lb" for="key">{{ label }}</label>
    <div class="rowf">
      <input
        id="key" ref="field" v-model="value" class="in" type="password" autocomplete="off" spellcheck="false" :disabled="busy"
        :placeholder="saved ? t('key.replace') : t('key.paste')" :aria-invalid="!!problem" aria-describedby="key-problem" @keydown.enter.prevent="submit()"
      />
      <button v-if="button" type="button" class="btn" :class="{ pri: !saved }" data-testid="key-save" :disabled="busy" @click="save()"><span class="either"><span :class="{ off: busy }">{{ button }}</span><span :class="{ off: !busy }">{{ t('key.checking') }}</span></span></button>
    </div>
    <p id="key-problem" class="err" role="alert" :hidden="!problem">{{ problem }}</p>
    <button v-if="canForce" type="button" class="btn gap-tm" data-testid="key-force" @click="submit(true)">{{ t(works ? 'key.save_limited' : 'key.save_anyway') }}</button>
    <p v-if="provider.key_page" class="mute sm gap-ts">
      {{ t('key.create') }} <button type="button" class="link" data-testid="key-page" @click="openPage">{{ bare(provider.key_page) }}</button>
    </p>
  </div>
</template>
