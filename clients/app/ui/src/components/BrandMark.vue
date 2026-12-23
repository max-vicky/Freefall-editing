<script setup lang="ts">
import { brands } from '../brands'
import FreefallMark from './FreefallMark.vue'

withDefaults(defineProps<{ id: string; size?: number }>(), { size: 18 })
</script>

<template>
  <!-- Constants of brands.ts, never text from outside. -->
  <svg v-if="brands[id]" :width="size" :height="size" viewBox="0 0 24 24" fill="currentColor" aria-hidden="true" v-html="brands[id]" />
  <FreefallMark v-else :size="size" />
</template>
