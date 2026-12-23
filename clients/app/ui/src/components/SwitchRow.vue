<script setup lang="ts">
defineProps<{ on: boolean; label: string; hint?: string }>()
const emit = defineEmits<{ toggle: [boolean] }>()
</script>

<template>
  <button type="button" class="opt" role="switch" :aria-checked="on" @click="emit('toggle', !on)">
    <span class="grow">{{ label }}<small v-if="hint">{{ hint }}</small></span><span class="sw"></span>
  </button>
</template>
