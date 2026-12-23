<script setup lang="ts">
import { computed } from 'vue'
import { t } from '../i18n'
import { grouped, NOTED } from '../providers'
import type { Provider } from '../types'
import BrandMark from './BrandMark.vue'
import DropMenu from './DropMenu.vue'
import MenuItem from './MenuItem.vue'

const props = defineProps<{ providers: Provider[]; modelValue: string }>()
const emit = defineEmits<{ 'update:modelValue': [string] }>()
const groups = computed(() => grouped(props.providers))
const name = computed(() => props.providers.find((p) => p.id === props.modelValue)?.name ?? '')
</script>

<template>
  <DropMenu look="select" menu-class="wide" data-testid="provider" :name="t('models.provider')" :value="name">
    <template #icon><BrandMark :id="modelValue" /></template>
    <template #default="{ done }">
      <template v-for="g in groups" :key="g.key">
        <p class="mhead" role="presentation">{{ t('models.' + g.key + '_key') }}</p>
        <MenuItem v-for="p in g.list" :key="p.id" :data-provider="p.id" :checked="p.id === modelValue" @click="done(); emit('update:modelValue', p.id)">
          <template #icon><BrandMark :id="p.id" /></template>{{ p.name }}
          <template v-if="NOTED.includes(p.id)" #end><span class="mnote">{{ t('provider.' + p.id + '.note') }}</span></template>
        </MenuItem>
      </template>
    </template>
  </DropMenu>
</template>
