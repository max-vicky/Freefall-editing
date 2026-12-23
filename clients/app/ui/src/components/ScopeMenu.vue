<script setup lang="ts">
import { computed, nextTick, ref } from 'vue'
import type { Api } from '../api'
import { asAppError } from '../api'
import { appChoices, appLabel, filterApps, type AppChoice } from '../apps'
import { format, t } from '../i18n'
import type { ModeName } from '../types'
import DropMenu from './DropMenu.vue'
import Icon from './Icon.vue'
import MenuItem from './MenuItem.vue'

// What Freefall can see: the whole screen, or the windows of one app. The open
// apps are read each time the menu opens. Background always works in one app.
const props = defineProps<{ api: Pick<Api, 'listApps'>; mode: ModeName; modelValue: string }>()
const emit = defineEmits<{ 'update:modelValue': [string] }>()
const drop = ref<InstanceType<typeof DropMenu>>()
const apps = ref<AppChoice[] | null>(null)
const problem = ref('')
const query = ref('')
const one = computed(() => props.mode === 'background')
const found = computed(() => filterApps(apps.value ?? [], query.value))
const label = computed(() =>
  props.modelValue ? format('scope.only', { app: appLabel(props.modelValue) }) : one.value ? t('scope.pick') : t('scope.screen'),
)

async function load() {
  query.value = ''
  problem.value = ''
  try {
    apps.value = appChoices(await props.api.listApps())
    // The chosen app was closed: do not keep a choice that is not there.
    if (props.modelValue && !apps.value.some((a) => a.name === props.modelValue)) emit('update:modelValue', '')
  } catch (e) {
    apps.value = []
    problem.value = asAppError(e).detail ?? t('error.no_apps')
  }
  await nextTick()
  drop.value?.place()
}
defineExpose({ show: () => drop.value?.show() })
</script>

<template>
  <DropMenu ref="drop" class="scope" data-testid="scope" role="dialog" menu-class="scopemenu" :name="t('scope.label')" :value="label" @open="load">
    <template #icon><Icon :name="modelValue || one ? 'app-window' : 'monitor'" /></template>
    <template #default="{ done }">
      <MenuItem v-if="!one" data-scope="screen" :checked="!modelValue" @click="done(); emit('update:modelValue', '')">
        <template #icon><Icon name="monitor" /></template>{{ t('scope.screen') }}
      </MenuItem>
      <p class="mhead" data-testid="scope-head">{{ t(one ? 'scope.background' : 'scope.app') }}</p>
      <div class="afind">
        <Icon name="search" :size="14" />
        <input v-model="query" type="search" class="in" autocomplete="off" :placeholder="t('scope.find')" :aria-label="t('scope.find')" />
      </div>
      <div class="applist" role="group" data-list :aria-label="t('scope.open_apps')">
        <MenuItem v-for="a in found" :key="a.name" :data-app="a.name" :checked="a.name === modelValue" @click="done(); emit('update:modelValue', a.name)">{{ a.label }}</MenuItem>
        <p v-if="problem" role="alert">{{ problem }}</p>
        <p v-else-if="!apps">{{ t('scope.loading') }}</p>
        <p v-else-if="!apps.length">{{ t('scope.none') }}</p>
        <p v-else-if="!found.length">{{ format('scope.no_match', { q: query.trim() }) }}</p>
      </div>
    </template>
  </DropMenu>
</template>
