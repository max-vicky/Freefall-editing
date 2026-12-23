<script setup lang="ts">
import { computed } from 'vue'
import { t } from '../i18n'
import type { ModeName } from '../types'
import DropMenu from './DropMenu.vue'
import Icon from './Icon.vue'
import MenuItem from './MenuItem.vue'

// What Freefall may do. Drive is listed while it is off; picking it opens the
// setting that allows it. A scripted model never acts, so it has no acting modes.
const props = defineProps<{ modes: ModeName[]; gated: ModeName[]; scripted: boolean; modelValue: ModeName }>()
const emit = defineEmits<{ 'update:modelValue': [ModeName]; locked: [] }>()
const shown = computed(() => props.modes.filter((m) => !props.scripted || m === 'dry-run' || m === 'guide'))
const locked = (m: ModeName) => props.gated.includes(m)
</script>

<template>
  <DropMenu class="mode" data-testid="mode" :name="t('mode.label')" :value="t('mode.' + modelValue)">
    <template #icon><Icon name="route" /></template>
    <template #default="{ done }">
      <MenuItem
        v-for="m in shown" :key="m" :data-mode="m" :checked="m === modelValue" :hint="t(`mode.${m}.${locked(m) ? 'locked' : 'hint'}`)"
        @click="done(); locked(m) ? emit('locked') : emit('update:modelValue', m)"
      >{{ t('mode.' + m) }}</MenuItem>
    </template>
  </DropMenu>
</template>
