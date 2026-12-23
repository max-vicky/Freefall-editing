<script setup lang="ts">
import { computed, onMounted, ref } from 'vue'
import type { Api } from '../api'
import { appLabel } from '../apps'
import { format, t } from '../i18n'
import type { NotesAnswer } from '../types'
import ConfirmRemove from './ConfirmRemove.vue'

// One line per app that the model follows there. The brain keeps them.
const props = defineProps<{ api: Pick<Api, 'notes'> }>()
const stored = ref<NotesAnswer | null>(null)
const app = ref('')
const appField = ref<HTMLInputElement>()
const note = ref('')
const problem = ref('')
const rows = computed(() => Object.entries(stored.value?.apps ?? {}))

async function send(...args: Parameters<Api['notes']>): Promise<boolean> {
  problem.value = ''
  try {
    const a = await props.api.notes(...args)
    if (!a.ok) {
      problem.value = a.error ?? t('settings.error')
      return false
    }
    stored.value = a
    return true
  } catch (e) {
    problem.value = String(e)
    return false
  }
}
async function add() {
  if (!app.value.trim() || !note.value.trim()) return
  if (await send('add', app.value.trim(), note.value.trim())) note.value = ''
}
async function remove(name: string) {
  if (await send('remove', name)) appField.value?.focus()
}
onMounted(() => send('list'))
</script>

<template>
  <ul v-if="rows.length" class="grp panel gap-tm" data-testid="notes">
    <li v-for="[name, lines] in rows" :key="name" class="opt">
      <span class="grow">{{ appLabel(name) }}<small v-for="l in lines" :key="l">{{ l }}</small></span>
      <ConfirmRemove :label="t('stt.remove')" :name="format('privacy.notes.remove', { app: appLabel(name) })" :question="t('privacy.notes.ask')" @yes="remove(name)" />
    </li>
  </ul>
  <form class="rowf nadd gap-tm" @submit.prevent="add">
    <input ref="appField" v-model="app" class="in" type="text" maxlength="80" :placeholder="t('privacy.notes.app')" :aria-label="t('privacy.notes.app.label')" />
    <input v-model="note" class="in" type="text" maxlength="200" :placeholder="t('privacy.notes.note')" :aria-label="t('privacy.notes.note')" />
    <button type="submit" class="btn" data-testid="note-add" :disabled="!app.trim() || !note.trim()">{{ t('privacy.notes.add') }}</button>
  </form>
  <p v-if="problem" class="err" role="alert">{{ problem }}</p>
</template>
