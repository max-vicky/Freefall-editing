<script setup lang="ts">
import { t } from '../i18n'
import type { ChatgptSignIn } from '../types'

// The words under a provider without a key: where it runs, and the Codex sign-in.
defineProps<{ id: string; signIn: ChatgptSignIn | null; checking: boolean }>()
const emit = defineEmits<{ recheck: [] }>()
</script>

<template>
  <div>
    <p class="mute sm">{{ t('provider.' + id + '.about') }}</p>
    <template v-if="id === 'chatgpt'">
      <p v-if="checking || signIn" class="gap-tm" role="status" data-testid="chatgpt-status">{{ checking ? t('chatgpt.checking') : t('chatgpt.' + signIn) }}</p>
      <button type="button" class="btn gap-tm" data-testid="chatgpt-check" :disabled="checking" @click="emit('recheck')">{{ t(signIn ? 'recheck' : 'models.chatgpt.check') }}</button>
    </template>
  </div>
</template>
