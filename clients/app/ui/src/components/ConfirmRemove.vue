<script setup lang="ts">
import { nextTick, ref } from 'vue'
import { t } from '../i18n'

// A removal that cannot be undone, asked once more in its own place.
defineProps<{ label: string; question: string; name?: string }>()
const emit = defineEmits<{ yes: [] }>()
const asking = ref(false)
const first = ref<HTMLButtonElement>()
const keep = ref<HTMLButtonElement>()
async function ask(on: boolean) {
  asking.value = on
  await nextTick()
  ;(on ? keep : first).value?.focus()
}
function yes(e: MouseEvent) {
  // The second half of a double click on the first button lands here, before the question was read.
  if (e.detail > 1) return
  asking.value = false
  emit('yes')
}
</script>

<template>
  <span class="sure">
    <template v-if="asking">
      <span class="sm">{{ question }}</span>
      <button ref="keep" type="button" class="btn quiet" data-act="keep" @click="ask(false)">{{ t('history.keep') }}</button>
      <button type="button" class="btn bad" data-act="yes" @click="yes">{{ label }}</button>
    </template>
    <button v-else ref="first" type="button" class="btn" data-act="ask" :aria-label="name" @click="ask(true)"><slot>{{ label }}</slot></button>
  </span>
</template>
