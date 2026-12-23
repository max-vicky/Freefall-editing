<script setup lang="ts">
import Icon from './Icon.vue'

defineProps<{ checked: boolean; hint?: string }>()
</script>

<template>
  <button type="button" class="mi" role="menuitemradio" :aria-checked="checked">
    <Icon name="check" class="tick" /><slot name="icon" /><span class="wrap"><slot /><small v-if="hint">{{ hint }}</small></span><slot name="end" />
  </button>
</template>
