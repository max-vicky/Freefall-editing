import { computed, ref, watch } from 'vue'
import type { Api } from './api'
import type { ChatgptSignIn, SettingsView } from './types'

/** Choosing a provider, the same in setup and in Settings. The ChatGPT plan is
 * taken only with a ChatGPT sign-in: until then the screen shows it, with what
 * is missing, and the settings keep the provider that works. */
export function useProvider(api: Pick<Api, 'settingsSet' | 'chatgptCheck'>, view: () => SettingsView, changed: (v: SettingsView) => void) {
  const waiting = ref(false)
  const checking = ref(false)
  const signIn = ref<ChatgptSignIn | null>(null)
  const id = computed(() => (waiting.value ? 'chatgpt' : view().settings.provider))
  const provider = computed(() => view().providers.find((p) => p.id === id.value) ?? null)
  watch(() => view().settings.provider, () => (waiting.value = false))

  async function set(next: string) {
    changed(await api.settingsSet({ provider: next, model: '' }))
  }
  /** True when the ChatGPT plan can be used now. */
  async function recheck(): Promise<boolean> {
    checking.value = true
    try {
      signIn.value = await api.chatgptCheck()
    } catch {
      signIn.value = 'unknown'
    } finally {
      checking.value = false
    }
    if (signIn.value !== 'chatgpt') return false
    if (waiting.value) await set('chatgpt')
    return true
  }
  async function pick(next: string) {
    signIn.value = null
    waiting.value = next === 'chatgpt' && view().settings.provider !== 'chatgpt'
    if (next === 'chatgpt') await recheck()
    else if (next !== view().settings.provider) await set(next)
  }
  return { id, provider, waiting, checking, signIn, pick, recheck }
}
