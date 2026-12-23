<script setup lang="ts">
// "Ctrl+Space" as keys.
defineProps<{ keys: string }>()
</script>

<template>
  <span class="keys"><kbd v-for="k in keys.split('+')" :key="k" class="kbd">{{ k }}</kbd></span>
</template>
