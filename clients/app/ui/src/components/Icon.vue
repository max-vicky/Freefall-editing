<script setup lang="ts">
import { icons, type IconName } from '../icons'

withDefaults(defineProps<{ name: IconName; size?: number }>(), { size: 16 })
</script>

<template>
  <!-- Constants of icons.ts, never text from outside. -->
  <svg
    :width="size" :height="size" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.75"
    stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" v-html="icons[name]"
  />
</template>
