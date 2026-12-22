import assert from 'node:assert/strict'
import test from 'node:test'
import { runInNewContext } from 'node:vm'
import { setLanguage, t, getLanguage } from '../src/i18n.ts'
import { launcherScript, modules } from './launcher-source.mjs'

const page = modules.find(file => file.fileName === 'pages/achievements.ts').getText()
  .replace(/^import .*$/gm, '').replace(/^export .*$/gm, '')
const esc = value => String(value).replace(/[&<>"']/g, c => `&#${c.charCodeAt(0)};`)
const item = (id, more = {}) => ({
  id, name: `Name ${id}`, detail: `Detail ${id}`, points: 20, percent: 0, goal: null, unlocked: false,
  unlockedAt: null, secret: false, platinum: false, share: null, rare: false, missable: false, ...more,
})

function fixture(list, more = {}) {
  const results = {}
  const s = {
    Intl, Date, Number, Math, String, Boolean,
    esc, t, tx: (...args) => esc(t(...args)), getLanguage, backendText: String, icons: { trophy: 'TROPHY', lock: 'LOCK' },
    tab: 'Achievements', config: { paths: { dataDir: 'data' } }, renderPane() { s.drawn = (s.drawn ?? 0) + 1 },
    achievements: { recorded: true, unlocked: list.filter(a => a.unlocked).length, list },
    achievementsRequest: 0, achievementsFilter: 'all', achievementsSearch: '', achievementsRevealed: false,
    el: id => id === 'achievements-results' ? results : null, results, ...more,
  }
  runInNewContext(launcherScript(page), s)
  return s
}
const titles = html => [...html.matchAll(/<h3><bdi>(.*?)<\/bdi>/g)].map(m => m[1])

test('locked story achievements stay masked, in the list and in the search, until shown', async () => {
  globalThis.document = { documentElement: {} }
  await setLanguage('en', null)
  const s = fixture([item(1, { secret: true }), item(2, { secret: true, unlocked: true, percent: 100 }), item(3)])
  assert.deepEqual(titles(s.render()), ['Name 2', 'Hidden achievement', 'Name 3'])
  assert.doesNotMatch(s.render(), /Name 1|Detail 1/)
  s.searchAchievements('detail 1')
  assert.deepEqual(titles(s.results.innerHTML), [])
  await s.runAchievementAction('achievements-reveal')
  assert.equal(s.drawn, 1)
  assert.deepEqual(titles(s.render()), ['Name 1'])
})

test('the filters, order and progress follow what the game kept', async () => {
  await setLanguage('en', null)
  const s = fixture([
    item(1), item(2, { percent: 22, goal: 100 }), item(3, { percent: 40 }),
    item(4, { unlocked: true, percent: 100, unlockedAt: 1_700_000_000 }), item(5, { unlocked: true, percent: 100, unlockedAt: 1_800_000_000 }),
  ])
  assert.deepEqual(titles(s.render()), ['Name 5', 'Name 4', 'Name 3', 'Name 2', 'Name 1'])
  assert.match(s.render(), /2 of 5 unlocked<span>40%/)
  assert.match(s.render(), /22 \/ 100/)
  await s.runAchievementAction('achievements-filter', { dataset: { filter: 'in-progress' } })
  assert.deepEqual(titles(s.render()), ['Name 3', 'Name 2'])
})

test('names from the player’s own files are escaped, and a slow older read is dropped', async () => {
  await setLanguage('en', null)
  const s = fixture([item(1, { name: '<img src=x>', detail: '<b>' }), item(900, { name: '', detail: '' })])
  assert.doesNotMatch(s.render(), /<img|<b>/)
  assert.ok(titles(s.render()).includes('Achievement 900'))
  const answers = []
  s.getAchievements = () => new Promise((resolve, reject) => answers.push({ resolve, reject }))
  const [older, newer] = [s.refreshAchievements(), s.refreshAchievements()]
  answers[1].resolve({ recorded: false, unlocked: 0, list: [] })
  answers[0].reject(new Error('late'))
  await Promise.all([older, newer])
  assert.equal(s.achievementsError, undefined)
  assert.equal(s.achievements.recorded, false)
})

test('typing in the search field reaches the page', () => {
  const main = modules.find(file => file.fileName === 'main.ts').getText()
  const input = main.slice(main.indexOf("addEventListener('input'"))
  assert.match(input, /target\.id === 'achievements-search'\) \{\s+searchAchievements\(target\.value\)/)
})
