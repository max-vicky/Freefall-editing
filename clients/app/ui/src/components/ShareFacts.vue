<script setup lang="ts">
import { computed } from 'vue'
import { t } from '../i18n'
import type { SettingsView } from '../types'
import BrandMark from './BrandMark.vue'

// What is sent and to whom: the same four facts in setup, before a request and in Settings.
const props = defineProps<{ view: SettingsView; flat?: boolean }>()
const who = computed(() => props.view.recipients.join(', '))
</script>

<template>
  <dl class="facts panel" :class="{ flat }" data-testid="share">
    <div><dt>{{ t('share.screen') }}</dt><dd>{{ t('share.screen.text') }}</dd></div>
    <div><dt>{{ t('share.request') }}</dt><dd>{{ t('share.request.text') }}</dd></div>
    <div>
      <dt>{{ t('share.to') }}</dt>
      <dd data-testid="share-who"><span v-if="who" class="ic"><BrandMark :id="view.settings.provider" />{{ who }}</span><template v-else>{{ t('share.nobody') }}</template></dd>
    </div>
    <div><dt>{{ t('share.stop') }}</dt><dd>{{ t('share.stop.text') }}</dd></div>
  </dl>
</template>
