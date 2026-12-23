<script setup lang="ts">
import type { Api } from '../api'
import { t } from '../i18n'
import Icon from './Icon.vue'

defineProps<{ api: Pick<Api, 'hideWindow'> }>()
</script>

<template>
  <button type="button" class="ib" data-testid="close" :aria-label="t('nav.close')" :title="t('nav.close')" @click="api.hideWindow()"><Icon name="x" /></button>
</template>
