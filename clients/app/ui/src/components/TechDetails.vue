<script setup lang="ts">
import { computed, ref } from 'vue'
import { format, t } from '../i18n'
import { failure, nothingSent, readLines } from '../outcome'
import type { HistoryEntry } from '../types'
import Icon from './Icon.vue'

// The task's log as labelled facts, and the whole log to copy for a bug report.
const props = defineProps<{ entry: HistoryEntry }>()
const open = ref(false)
const copied = ref<'' | 'yes' | 'no'>('')
const o = computed(() => readLines(props.entry.lines))
const word = computed(() => (props.entry.mode === 'dry-run' ? 'tech.planned' : props.entry.mode === 'guide' ? 'tech.shown' : 'tech.done'))
const quiet = computed(() => failure(props.entry.error).kind === 'declined' || nothingSent(o.value, props.entry.state))
const raw = computed(() => [...props.entry.lines, ...(props.entry.error ? [`error: ${props.entry.error}`] : [])].join('\n'))
// The headline already says it for the failures it knows; the exact words help with the rest.
const problem = computed(() => (props.entry.error && failure(props.entry.error).kind !== 'other' ? props.entry.error : ''))

/** "Anthropic (planner, safety check)" as "Anthropic, to plan the steps, to check safety". */
const sentTo = computed(() =>
  (o.value.sentTo ?? '')
    .split('; ')
    .map((s) => {
      const m = s.match(/^(.+) \(([^()]+)\)$/)
      if (!m) return s
      return [m[1], ...m[2]!.split(', ').map((r) => {
        const key = 'tech.role.' + r.replaceAll(' ', '-')
        return t(key) === key ? r : t(key)
      })].join(', ')
    })
    .join('; '),
)

async function copy() {
  try {
    await navigator.clipboard.writeText(raw.value)
    copied.value = 'yes'
  } catch {
    copied.value = 'no'
  }
  setTimeout(() => (copied.value = ''), 1500)
}
</script>

<template>
  <div class="log">
    <button type="button" data-testid="tech" :aria-expanded="open" @click="open = !open"><Icon name="chevron-right" :size="14" />{{ t('tech.title') }}</button>
    <template v-if="open">
      <dl class="tech" data-testid="tech-facts">
        <div v-if="problem"><dt>{{ t('tech.problem') }}</dt><dd>{{ problem }}</dd></div>
        <div><dt>{{ t('tech.sent') }}</dt><dd>{{ quiet ? t('tech.sent.nothing') : o.sentTo === '' ? t('share.nobody') : o.sentTo === null ? t('tech.unknown') : sentTo }}</dd></div>
        <div>
          <dt>{{ t('tech.steps') }}</dt>
          <dd>
            <ol v-if="o.steps.length" class="steps">
              <li v-for="(s, i) in o.steps" :key="i" :class="{ no: !s.ok }">
                <Icon :name="s.ok ? 'check' : 'x'" :size="14" /><span>{{ format('tech.step', { n: i + 1 }) }}</span><span>{{ s.ok ? t(word) : s.detail || t('tech.not_done') }}</span>
              </li>
            </ol>
            <template v-else>{{ t('tech.steps.none') }}</template>
          </dd>
        </div>
        <div v-if="o.escaped"><dt>{{ t('tech.ended') }}</dt><dd>{{ t('tech.ended.esc') }}</dd></div>
        <div v-if="o.brain"><dt>{{ t('tech.brain') }}</dt><dd>{{ o.brain }}, {{ t(o.ownBrain ? 'tech.brain.own' : 'tech.brain.other') }}</dd></div>
        <div v-if="o.session"><dt>{{ t('tech.session') }}</dt><dd><code>{{ o.session }}</code></dd></div>
      </dl>
      <button v-if="raw" type="button" class="btn quiet sm" data-testid="copy-log" @click="copy">
        <Icon name="copy" :size="14" />{{ t(copied === 'yes' ? 'tech.copied' : copied === 'no' ? 'tech.copy_failed' : 'tech.copy') }}
      </button>
    </template>
  </div>
</template>
