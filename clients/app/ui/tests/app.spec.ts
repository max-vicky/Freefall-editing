import { flushPromises, mount, type VueWrapper } from '@vue/test-utils'
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'
import App from '../src/App.vue'
import { lang, setLang } from '../src/i18n'
import { mockApi, step, view } from './fixtures'

let w: VueWrapper
beforeEach(() => setLang('en'))
afterEach(() => w?.unmount())

async function start(over: Record<string, unknown> = {}) {
  const m = mockApi(over)
  w = mount(App, { props: { api: m.api }, attachTo: document.body })
  await flushPromises()
  return { api: m.api, emit: (name: string, p: unknown) => { (m.handlers[name] as (p: unknown) => void)(p); return flushPromises() } }
}
const press = async (sel: string) => {
  await w.get(sel).trigger('click')
  await flushPromises()
}
const mode = async (m: string) => {
  await press('[data-testid="mode"]')
  await press(`[data-mode="${m}"]`)
}
const ask = async (text: string) => {
  await w.get('textarea').setValue(text)
  await w.get('form').trigger('submit')
  await flushPromises()
}
const draft = () => (w.get('textarea').element as HTMLTextAreaElement).value
const boot = (over = {}) => vi.fn(async () => ({ run: 7, lang: 'en', fake: false, backend: 'x', modes: ['dry-run', 'background', 'guide', 'drive'], gated: ['drive'], brain: { state: 'connected' }, ...over }))
const entry = (o = {}) => ({ uid: '6-1', text: 'open mail', mode: 'guide', app: null, state: 'done', started_ms: Date.now(), lines: [], error: null, ...o })

describe('App', () => {
  it('asks with the chosen mode and clears the box', async () => {
    const { api } = await start()
    await mode('guide')
    await ask('open settings')
    expect(api.ask).toHaveBeenCalledWith('open settings', 'guide', null)
    expect(draft()).toBe('')
    expect(w.get('[data-testid="result"]').attributes('data-state')).toBe('running')
  })
  it('shows task updates from the backend and Stop calls stop_task', async () => {
    const { api, emit } = await start()
    await emit('task', { id: 7, text: 'run', mode: 'dry-run', state: 'running', lines: [], error: null })
    expect(w.text()).toContain('Working')
    await press('[data-testid="stop"]')
    expect(api.stopTask).toHaveBeenCalledWith(7)
    await emit('task', { id: 7, text: 'run', mode: 'dry-run', state: 'stopped', lines: [], error: null })
    expect(w.text()).toContain('Stopped')
    expect(w.find('[data-testid="stop"]').exists()).toBe(false)
  })
  it('translates a refusal from Rust by its code and keeps the request', async () => {
    await start({ ask: vi.fn(async () => { throw { code: 'busy', detail: null } }) })
    await ask('x')
    expect(w.get('[role="alert"]').text()).toContain('A task is already running')
    expect(draft()).toBe('x')
  })
  it('shows that a request waits for the brain to start', async () => {
    let go = (_: number) => {}
    await start({ ask: vi.fn(() => new Promise<number>((r) => (go = r))) })
    await ask('x')
    expect(w.text()).toContain('Starting…')
    go(1)
    await flushPromises()
    expect(w.text()).not.toContain('Starting…')
  })
  it('keeps the request through a look at History', async () => {
    await start()
    await w.get('textarea').setValue('half a thought')
    await press('[data-nav="history"]')
    await press('[data-testid="back"]')
    expect(draft()).toBe('half a thought')
  })
  it('follows the backend language, Dutch included', async () => {
    await start({ boot: boot({ lang: 'nl' }) })
    expect(lang.value).toBe('nl')
    expect(w.text()).toContain('Probeer een van deze')
    expect(w.get('textarea').attributes('aria-label')).toContain('Vraag Freefall')
  })
  it('without a key there is no request box, only the field that fixes it', async () => {
    let ready = false
    const { api } = await start({ settingsGet: vi.fn(async () => view({ model_ready: ready })), keySet: vi.fn(async () => { ready = true }) })
    expect(w.find('textarea').exists()).toBe(false)
    await w.get('input[type="password"]').setValue('a-test-key-that-is-long-enough')
    await press('[data-testid="key-save"]')
    expect(api.keySet).toHaveBeenCalled()
    expect(w.find('textarea').exists()).toBe(true)
  })
  it('says when the brain is gone and retries; nothing about it while it works', async () => {
    const { api, emit } = await start()
    expect(w.text()).not.toMatch(/brain/i)
    await emit('brain', { state: 'disconnected', detail: 'nothing answers' })
    expect(w.text()).toContain('can’t start tasks right now')
    await press('[data-testid="retry"]')
    expect(api.brainStatus).toHaveBeenCalledWith(true)
    expect(w.find('textarea').exists()).toBe(true)
  })
  it('works in one app: picks it and sends it with the request', async () => {
    const { api } = await start()
    await press('[data-testid="scope"]')
    await press('[data-app="gedit"]')
    expect(w.get('[data-testid="scope"]').text()).toBe('Only Text Editor')
    expect(w.get('[data-testid="who"]').text()).toContain('sees Text Editor')
    await ask('type hello')
    expect(api.ask).toHaveBeenCalledWith('type hello', 'dry-run', 'gedit')
  })
  it('Whole screen sends no app', async () => {
    const { api } = await start()
    await ask('hi')
    expect(api.ask).toHaveBeenCalledWith('hi', 'dry-run', null)
  })
  it('Background needs an app first and opens the list, without asking the backend', async () => {
    const { api } = await start()
    await mode('background')
    await ask('hi')
    expect(api.ask).not.toHaveBeenCalled()
    expect(w.get('[data-testid="scope-head"]').text()).toBe('Background needs one app')
  })
  it('a plan can be done for real, in the app that is picked next', async () => {
    const { api } = await start({ listTasks: vi.fn(async () => [{ id: 1, text: 'write', mode: 'dry-run', app: null, state: 'done', lines: ['c1 ok=true'], error: null }]) })
    await press('[data-testid="act"]')
    expect(draft()).toBe('write')
    await press('[data-app="gedit"]')
    await w.get('form').trigger('submit')
    expect(api.ask).toHaveBeenCalledWith('write', 'background', 'gedit')
  })
  it('a talk key that could not start says why', async () => {
    const { emit } = await start()
    await press('[data-nav="settings"]')
    await emit('refused', { code: 'mic', detail: 'no microphone found' })
    expect(w.get('[role="alert"]').text()).toContain('no microphone found')
  })
  it('the close button hides the window', async () => {
    const { api } = await start()
    await press('[data-testid="close"]')
    expect(api.hideWindow).toHaveBeenCalled()
  })
  it('a first run starts with setup; its dry run is the first task', async () => {
    const { api } = await start({
      settingsGet: vi.fn(async () => view({}, { onboarded: false })),
      onboarding: vi.fn(async (a: string) => ({ ...step('ready'), flow: { step: 'ready', finished: a === 'next' } })),
    })
    expect(w.find('[data-testid="onboarding"]').exists()).toBe(true)
    expect(w.find('[data-testid="talk"]').exists()).toBe(false)
    await press('[data-testid="practice-run"]')
    expect(api.ask).toHaveBeenCalledWith(expect.stringContaining('shopping list'), 'dry-run', null)
    expect(w.find('[data-testid="onboarding"]').exists()).toBe(false)
  })
  it('a refusal for the missing disclosure shows What is sent', async () => {
    let covered = true
    await start({ ask: vi.fn(async () => { covered = false; throw { code: 'consent', detail: null } }), settingsGet: vi.fn(async () => view({ consent_covered: covered })) })
    await ask('hi')
    expect(w.find('[data-testid="share"]').exists()).toBe(true)
    await press('[data-testid="accept"]')
    expect(draft()).toBe('hi')
  })
  it('tells the backend the mode and app for the talk key', async () => {
    const { api } = await start()
    await mode('guide')
    expect(api.setContext).toHaveBeenLastCalledWith('guide', null)
  })
  it('History Run again asks again in the same mode and app', async () => {
    const { api } = await start({ historyList: vi.fn(async () => [entry({ app: 'gedit' })]) })
    await press('[data-nav="history"]')
    await press('[data-uid="6-1"]')
    await press('[data-testid="again"]')
    expect(api.ask).toHaveBeenCalledWith('open mail', 'guide', 'gedit')
  })
  it('back from History returns to Settings when it was opened there', async () => {
    await start()
    await press('[data-testid="who"]')
    await press('[data-testid="open-history"]')
    await press('[data-testid="back"]')
    expect(w.find('[data-testid="settings"]').exists()).toBe(true)
  })
  it('Drive unlocks only with consent, and revoking drops back to a dry run', async () => {
    let on = true
    const { api, emit } = await start({ settingsGet: vi.fn(async () => view({}, { drive_consent: on })) })
    await mode('drive')
    expect(api.setContext).toHaveBeenLastCalledWith('drive', null)
    on = false
    await emit('brain', { state: 'connected' })
    expect(api.setContext).toHaveBeenLastCalledWith('dry-run', null)
    await mode('drive')
    w.get('[data-testid="drive-switch"]')
  })
  it('One box shows the last task; Conversation shows them all, the box at the bottom', async () => {
    let layout: 'one-box' | 'conversation' = 'one-box'
    const { emit } = await start({
      settingsGet: vi.fn(async () => view({}, { home_layout: layout })), historyList: vi.fn(async () => [entry({ uid: '7-1', text: 'second' }), entry({ text: 'first' })]),
      listTasks: vi.fn(async () => [{ id: 1, text: 'second', mode: 'guide', app: null, state: 'done', lines: [], error: null }]),
    })
    expect(w.findAll('[data-testid="result"]')).toHaveLength(1)
    layout = 'conversation'
    await emit('brain', { state: 'connected' })
    expect(w.findAll('[data-testid="me"]').map((m) => m.text())).toEqual(['first', 'second'])
    expect(w.findAll('[data-testid="again"]')).toHaveLength(1)
    expect(w.get('.dock').find('textarea').exists()).toBe(true)
  })
})
