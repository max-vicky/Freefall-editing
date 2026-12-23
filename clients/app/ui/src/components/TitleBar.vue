<script setup lang="ts">
import type { Api } from '../api'
import { format, t } from '../i18n'
import CloseButton from './CloseButton.vue'
import FreefallMark from './FreefallMark.vue'
import Icon from './Icon.vue'

// The window has no frame of the system: this strip moves it and closes it to
// the tray. With `back` the arrow and the title are one button.
defineProps<{ api: Pick<Api, 'hideWindow'>; title?: string; back?: boolean; note?: string }>()
const emit = defineEmits<{ back: []; go: ['history' | 'settings'] }>()
</script>

<template>
  <header class="bar" :class="{ back }" data-tauri-drag-region>
    <button v-if="back" type="button" class="backbtn" data-testid="back" :aria-label="format('nav.back_from', { page: title ?? '' })" @click="emit('back')">
      <Icon name="arrow-left" :size="18" /><b>{{ title }}</b>
    </button>
    <template v-else>
      <FreefallMark :size="22" data-tauri-drag-region />
      <b data-tauri-drag-region>{{ t('app.name') }}</b>
    </template>
    <span class="spacer" data-tauri-drag-region></span>
    <span v-if="note" class="note" role="status">{{ note }}</span>
    <template v-if="!back">
      <button type="button" class="ib" data-nav="history" :aria-label="t('nav.history')" :title="t('nav.history')" @click="emit('go', 'history')"><Icon name="history" :size="18" /></button>
      <button type="button" class="ib" data-nav="settings" :aria-label="t('nav.settings')" :title="t('nav.settings')" @click="emit('go', 'settings')"><Icon name="settings" :size="18" /></button>
    </template>
    <CloseButton :api="api" />
  </header>
</template>
