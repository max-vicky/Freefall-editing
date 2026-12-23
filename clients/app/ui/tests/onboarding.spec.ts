import { flushPromises, mount } from '@vue/test-utils'
import { beforeEach, describe, expect, it, vi } from 'vitest'
import OnboardingView from '../src/components/OnboardingView.vue'
import { setLang } from '../src/i18n'
import { mockApi, step, view } from './fixtures'

beforeEach(() => setLang('en'))
const KEY = 'a-test-key-that-is-long-enough'

describe('OnboardingView', () => {
  const show = async (over: Record<string, unknown>, v = view()) => {
    const m = mockApi(over)
    const w = mount(OnboardingView, { props: { api: m.api, view: v }, attachTo: document.body })
    await flushPromises()
    return { ...m, w }
  }
  const press = async (w: Awaited<ReturnType<typeof show>>['w'], sel: string) => {
    await w.get(sel).trigger('click')
    await flushPromises()
  }

  it('offers no dry run with a key whose account cannot pay for one', async () => {
    const { w, api } = await show(
      { onboarding: vi.fn(async (a: string) => step(a === 'next' ? 'ready' : 'agent')), keyCheck: vi.fn(async () => 'limited') },
      view({ model_ready: false, key_state: 'missing' }),
    )
    await w.get('#key').setValue(KEY)
    await press(w, '[data-action="next"]')
    expect(api.keySet).not.toHaveBeenCalled()
    await press(w, '[data-testid="key-force"]')
    expect(api.keySet).toHaveBeenCalledTimes(1)
    expect(w.get('[data-testid="no-credit"]').text()).toContain('no credit left')
    expect(w.find('[data-testid="practice-run"]').exists()).toBe(false)
  })
  it('shows step n of 3, calling the backend for every move', async () => {
    const onboarding = vi.fn(async (a: string) => step(a === 'next' ? 'share' : 'agent'))
    const { w } = await show({ onboarding })
    expect(w.get('[data-testid="onb-step"]').text()).toBe('Step 1 of 3')
    await press(w, '[data-action="next"]')
    expect(onboarding).toHaveBeenLastCalledWith('next')
    expect(w.find('[data-testid="share"]').exists()).toBe(true)
    await press(w, '[data-action="back"]')
    expect(onboarding).toHaveBeenLastCalledWith('back')
    w.unmount()
  })
  it('one press checks and saves the key, then goes on', async () => {
    const onboarding = vi.fn(async () => step('agent'))
    const { api, w } = await show({ onboarding }, view({ model_ready: false }))
    expect(w.get('[data-action="next"]').text()).toBe('Save key and continue')
    await press(w, '[data-action="next"]')
    expect(w.text()).toContain('Paste your OpenAI key first.')
    expect(onboarding).not.toHaveBeenCalledWith('next')
    await w.get('input[type="password"]').setValue(KEY)
    await press(w, '[data-action="next"]')
    expect(api.keyCheck).toHaveBeenCalledWith('OPENAI_API_KEY', KEY)
    expect(api.keySet).toHaveBeenCalledWith('OPENAI_API_KEY', KEY)
    expect(onboarding).toHaveBeenLastCalledWith('next')
    w.unmount()
  })
  it('Enter in the key field is that same press', async () => {
    const onboarding = vi.fn(async () => step('agent'))
    const { w } = await show({ onboarding }, view({ model_ready: false }))
    await w.get('input[type="password"]').setValue(KEY)
    await w.get('input[type="password"]').trigger('keydown', { key: 'Enter' })
    await flushPromises()
    expect(onboarding).toHaveBeenLastCalledWith('next')
    w.unmount()
  })
  it('a key that could not be checked is kept, and setup goes on, only when asked to', async () => {
    const onboarding = vi.fn(async () => step('agent'))
    const { api, w } = await show({ onboarding, keyCheck: vi.fn(async () => 'unreachable') }, view({ model_ready: false }))
    await w.get('input[type="password"]').setValue(KEY)
    await press(w, '[data-action="next"]')
    expect(onboarding).not.toHaveBeenCalledWith('next')
    await press(w, '[data-testid="key-force"]')
    expect(api.keySet).toHaveBeenCalled()
    expect(onboarding).toHaveBeenLastCalledWith('next')
    w.unmount()
  })
  it('a refused key goes nowhere', async () => {
    const onboarding = vi.fn(async () => step('agent'))
    const { api, w } = await show({ onboarding, keyCheck: vi.fn(async () => 'refused') }, view({ model_ready: false }))
    await w.get('input[type="password"]').setValue(KEY)
    await press(w, '[data-action="next"]')
    expect(api.keySet).not.toHaveBeenCalled()
    expect(onboarding).not.toHaveBeenCalledWith('next')
    w.unmount()
  })
  it('picks the Demo model', async () => {
    const { api, w } = await show({})
    await press(w, '[data-testid="provider"]')
    await press(w, '[data-provider="demo"]')
    expect(api.settingsSet).toHaveBeenCalledWith({ provider: 'demo', model: '' })
    w.unmount()
  })
  it('the ChatGPT plan does not pass without a sign-in', async () => {
    const onboarding = vi.fn(async () => step('agent'))
    const { w } = await show({ onboarding })
    await press(w, '[data-testid="provider"]')
    await press(w, '[data-provider="chatgpt"]')
    await press(w, '[data-action="next"]')
    expect(onboarding).not.toHaveBeenCalledWith('next')
    expect(w.get('[data-testid="chatgpt-status"]').text()).toContain('Codex CLI not found')
    w.unmount()
  })
  it('the disclosure gate: the only way on is to agree', async () => {
    const calls: string[] = []
    const { w } = await show({
      onboarding: vi.fn(async (a: string) => { calls.push(a); return step('share') }),
      acceptConsent: vi.fn(async () => { calls.push('accept'); return view() }),
    }, view({ consent_covered: false }))
    expect(w.get('[data-testid="accept"]').text()).toBe('Agree and continue')
    expect(w.find('[data-action="later"]').exists()).toBe(false)
    await press(w, '[data-testid="accept"]')
    expect(calls).toEqual(['state', 'accept', 'next'])
    w.unmount()
  })
  it('the last page shows what this computer still needs, not what is fine', async () => {
    const permissionsCheck = vi.fn(async () => [{ id: 'screen', state: 'info' }, { id: 'microphone', state: 'missing' }, { id: 'elevated', state: 'info' }, { id: 'tray', state: 'ok' }])
    const { api, w } = await show({ onboarding: vi.fn(async () => step('ready')), permissionsCheck })
    expect(w.findAll('[data-perm]').map((r) => r.attributes('data-perm'))).toEqual(['microphone', 'elevated'])
    expect(w.get('[data-perm="elevated"]').text()).toContain('Esc twice may not reach Freefall')
    expect(w.get('[data-perm="microphone"]').text()).toContain('Windows Settings')
    await press(w, '[data-testid="recheck"]')
    expect(api.permissionsCheck).toHaveBeenCalledTimes(2)
    setLang('nl')
    await flushPromises()
    expect(w.get('[data-perm="elevated"]').text()).toContain('Vensters als beheerder')
    w.unmount()
  })
  it('the dry run is allowed only when sending is, and is what finishes setup', async () => {
    const onboarding = vi.fn(async (a: string) => (a === 'next' ? { ...step('ready'), flow: { step: 'ready', finished: true } } : step('ready')))
    const { w } = await show({ onboarding })
    await press(w, '[data-testid="practice-run"]')
    expect(w.emitted('finished')).toEqual([[true]])
    w.unmount()
    const blocked = await show({ onboarding: vi.fn(async () => step('ready', { may_send: false })) })
    expect(blocked.w.get('[data-testid="practice-run"]').attributes('disabled')).toBeDefined()
    blocked.w.unmount()
  })
  it('says finished when the backend does, also for Set up later', async () => {
    const done = (a: string) => ({ ...step('agent'), flow: { step: 'agent', finished: a !== 'state' } })
    const { w } = await show({ onboarding: vi.fn(async (a: string) => done(a)) })
    await press(w, '[data-action="later"]')
    expect(w.emitted('finished')).toEqual([[false]])
    w.unmount()
  })
})
