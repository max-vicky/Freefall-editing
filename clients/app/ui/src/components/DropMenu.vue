<script setup lang="ts">
import { nextTick, onBeforeUnmount, ref } from 'vue'
import Icon from './Icon.vue'

// A button that opens a menu: arrow keys, Home and End, Escape, a click or the
// focus elsewhere closes it. The menu is placed inside the window.
defineOptions({ inheritAttrs: false })
const props = withDefaults(
  defineProps<{ name: string; value: string; look?: 'pick' | 'select'; role?: 'menu' | 'dialog'; menuClass?: string }>(),
  { look: 'pick', role: 'menu', menuClass: '' },
)
const emit = defineEmits<{ open: [] }>()
const open = ref(false)
const trigger = ref<HTMLButtonElement>()
const menu = ref<HTMLElement>()

function place() {
  const b = trigger.value?.getBoundingClientRect()
  const m = menu.value
  if (!b || !m) return
  if (props.look === 'select') m.style.minWidth = `${b.width}px`
  m.style.maxHeight = ''
  const w = m.offsetWidth
  const h = m.offsetHeight
  const left = b.left + b.width / 2 > innerWidth / 2 && props.look === 'pick' ? b.right - w : b.left
  const below = b.bottom + 4
  // Never over its own button: on the side with the most room, and it scrolls when that is not enough.
  const under = innerHeight - 8 - below
  const over = b.top - 12
  const up = h > under && over > under
  const fits = Math.min(h, up ? over : under)
  if (fits < h) m.style.maxHeight = `${fits}px`
  m.style.left = `${Math.max(8, Math.min(left, innerWidth - w - 8))}px`
  m.style.top = `${up ? b.top - 4 - fits : below}px`
}
const items = () => Array.from(menu.value?.querySelectorAll<HTMLButtonElement>('.mi:not(:disabled)') ?? [])

async function show() {
  if (open.value) return
  open.value = true
  emit('open')
  document.addEventListener('pointerdown', outside, true)
  addEventListener('resize', hide)
  await nextTick()
  place()
  const first = menu.value?.querySelector<HTMLElement>('input') ?? items().find((i) => i.getAttribute('aria-checked') === 'true') ?? items()[0]
  first?.focus({ preventScroll: true })
  if (first?.classList.contains('mi')) first.scrollIntoView?.({ block: 'nearest' })
}
function hide() {
  if (!open.value) return
  open.value = false
  document.removeEventListener('pointerdown', outside, true)
  removeEventListener('resize', hide)
}
/** Close after a choice or Escape: the focus goes back to the button. */
function done() {
  hide()
  trigger.value?.focus({ preventScroll: true })
}
function outside(e: Event) {
  const n = e.target as Node
  if (!menu.value?.contains(n) && !trigger.value?.contains(n)) hide()
}
function left(e: FocusEvent) {
  const to = e.relatedTarget as Node | null
  if (to && !menu.value?.contains(to) && !trigger.value?.contains(to)) hide()
}
function key(e: KeyboardEvent) {
  if (e.key === 'Escape') {
    e.preventDefault()
    e.stopPropagation()
    done()
    return
  }
  const typing = e.target instanceof HTMLInputElement
  const list = items()
  const at = list.indexOf(e.target as HTMLButtonElement)
  let to: HTMLElement | null | undefined
  if (e.key === 'ArrowDown') to = typing ? menu.value?.querySelector<HTMLElement>('[data-list] .mi') : list[(at + 1) % list.length]
  else if (e.key === 'ArrowUp' && !typing)
    to = e.target === menu.value?.querySelector('[data-list] .mi') ? menu.value?.querySelector<HTMLElement>('input') : list[(at - 1 + list.length) % list.length]
  else if (e.key === 'Home' && !typing) to = list[0]
  else if (e.key === 'End' && !typing) to = list[list.length - 1]
  else if (e.key === 'Enter' && typing) {
    e.preventDefault()
    menu.value?.querySelector<HTMLElement>('[data-list] .mi')?.click()
    return
  } else return
  e.preventDefault()
  to?.focus()
}
onBeforeUnmount(hide)
defineExpose({ show, done, place })
</script>

<template>
  <span class="drop" :class="{ full: look === 'select' }">
    <button
      ref="trigger" type="button" :class="look === 'select' ? 'btn sel' : 'pick'" v-bind="$attrs" :aria-haspopup="role" :aria-expanded="open"
      :aria-label="`${name}: ${value}`" :title="value" @click="open ? hide() : show()"
    >
      <slot name="icon" /><span class="v">{{ value }}</span><Icon name="chevron-down" :size="14" />
    </button>
    <div v-if="open" ref="menu" class="menu" :class="menuClass" :role="role" :aria-label="name" @keydown="key" @focusout="left">
      <slot :done="done" />
    </div>
  </span>
</template>
