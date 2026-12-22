import { getAchievements, type Achievement } from '../api/achievements'
import { backendText } from '../backend-text'
import { icons } from '../controls'
import { getLanguage, t } from '../i18n'
import { el, tx } from '../render'
import { state } from '../state'
import type { AchievementFilter } from '../types'
import { esc } from '../ui'
import { type Page, views } from '../views'
import './achievements.css'

function redraw(): void {
  if (state.tab === 'Achievements') views.renderPane()
}

async function refreshAchievements(): Promise<void> {
  const { dataDir } = state.config.paths
  if (!dataDir) return
  const request = ++state.achievementsRequest
  state.achievementsError = undefined
  try {
    const read = await getAchievements(dataDir, getLanguage())
    if (request !== state.achievementsRequest) return
    state.achievements = read
  } catch (error) {
    if (request !== state.achievementsRequest) return
    state.achievements = undefined
    state.achievementsError = String(error)
  }
  redraw()
}

/** A story spoiler: its text stays out of the page and the search until it unlocks. */
const masked = (item: Achievement): boolean => item.secret && !item.unlocked && !state.achievementsRevealed

const nameOf = (item: Achievement): string =>
  masked(item) ? t('Hidden achievement') : item.name || t('Achievement {0}', item.id)

const kindOf = (item: Achievement): AchievementFilter =>
  item.unlocked ? 'unlocked' : item.percent > 0 ? 'in-progress' : 'locked'

function found(item: Achievement, query: string): boolean {
  if (!query) return true
  const text = masked(item) ? nameOf(item) : `${nameOf(item)}\n${item.detail}`
  return text.toLocaleLowerCase(getLanguage()).includes(query.toLocaleLowerCase(getLanguage()))
}

function visibleAchievements(): Achievement[] {
  const query = state.achievementsSearch.trim()
  const filter = state.achievementsFilter
  return (state.achievements?.list ?? [])
    .filter(item => (filter === 'all' || kindOf(item) === filter) && found(item, query))
    .sort((a, b) =>
      Number(b.unlocked) - Number(a.unlocked) ||
      (b.unlockedAt ?? 0) - (a.unlockedAt ?? 0) ||
      b.percent - a.percent ||
      a.id - b.id)
}

const number = (value: number, digits = 0): string =>
  new Intl.NumberFormat(getLanguage(), { maximumFractionDigits: digits }).format(value)

function statusOf(item: Achievement): string {
  if (item.unlocked) {
    return item.unlockedAt
      ? new Intl.DateTimeFormat(getLanguage(), { dateStyle: 'medium' }).format(new Date(item.unlockedAt * 1000))
      : t('Unlocked')
  }
  if (!item.percent) return t('Locked')
  // The game reports a percentage; a count is what it amounts to.
  return item.goal ? `${number(Math.floor(item.goal * item.percent / 100))} / ${number(item.goal)}` : `${item.percent}%`
}

function card(item: Achievement): string {
  const hidden = masked(item)
  const tags = [
    item.platinum && t('Platinum'),
    item.rare && t('Rare'),
    item.missable && !item.unlocked && t('Missable'),
  ].filter(Boolean) as string[]
  const facts = [
    item.share != null && t('{0}% of players', number(item.share, item.share < 10 ? 2 : 1)),
    item.points != null && `${number(item.points)} G`,
  ].filter(Boolean) as string[]
  return `<li class="achievement ${kindOf(item)}${item.platinum ? ' platinum' : ''}">
    <span class="achievement-badge" aria-hidden="true">${item.unlocked ? icons.trophy : icons.lock}</span>
    <div class="achievement-body">
      <h3><bdi>${esc(nameOf(item))}</bdi>${tags.map(tag => `<span class="achievement-tag">${esc(tag)}</span>`).join('')}</h3>
      ${hidden || !item.detail ? '' : `<p><bdi>${esc(item.detail)}</bdi></p>`}
      ${facts.length ? `<p class="achievement-facts">${facts.map(esc).join(' · ')}</p>` : ''}
    </div>
    <div class="achievement-state">
      <bdi${item.goal ? ' dir="ltr"' : ''}>${esc(statusOf(item))}</bdi>
      ${item.unlocked || !item.percent ? '' : `<span class="achievement-track" aria-hidden="true"><span style="width:${item.percent}%"></span></span>`}
    </div>
  </li>`
}

function listHtml(): string {
  const items = visibleAchievements()
  return items.length
    ? `<ul class="achievement-list">${items.map(card).join('')}</ul>`
    : `<p class="achievements-note">${tx('No achievements match.')}</p>`
}

function searchAchievements(value: string): void {
  state.achievementsSearch = value
  const host = el('achievements-results')
  if (host) host.innerHTML = listHtml()
}

function render(): string {
  if (!state.config.paths.dataDir) {
    return `<section class="card achievements-note"><p>${tx('Choose a data folder to see your achievements.')}</p>
      <button type="button" class="btn sm" data-jump-settings="launcher" data-focus-path="dataDir">${tx('Choose data folder')}</button></section>`
  }
  if (state.achievementsError) {
    return `<section class="card achievements-note" role="alert"><p>${esc(backendText(state.achievementsError))}</p>
      <button type="button" class="btn sm" data-action="achievements-refresh">${icons.refresh}<span>${tx('Refresh')}</span></button></section>`
  }
  const read = state.achievements
  if (!read) return `<p class="achievements-note" role="status">${tx('Loading achievements…')}</p>`

  const total = read.list.length
  const share = total ? Math.floor(read.unlocked * 100 / total) : 0
  const count = (kind: AchievementFilter) => kind === 'all' ? total : read.list.filter(item => kindOf(item) === kind).length
  const filters: [AchievementFilter, string][] =
    [['all', t('All')], ['unlocked', t('Unlocked')], ['in-progress', t('In progress')], ['locked', t('Locked')]]
  const spoilers = read.list.some(item => item.secret && !item.unlocked)
  return `<div class="achievements">
    <section class="card achievements-summary" aria-labelledby="achievements-heading">
      <h2 id="achievements-heading">${tx('{0} of {1} unlocked', read.unlocked, total)}<span>${share}%</span></h2>
      <div class="achievement-track wide" role="progressbar" aria-labelledby="achievements-heading" aria-valuemin="0" aria-valuemax="100" aria-valuenow="${share}"><span style="width:${share}%"></span></div>
      ${read.recorded ? '' : `<p>${tx('No progress yet. Load a save in the game once and it appears here.')}</p>`}
    </section>
    <div class="achievements-tools">
      <div class="achievements-filters" role="group" aria-label="${tx('Filter achievements')}">
        ${filters.map(([kind, label]) => `<button type="button" class="btn sm" data-action="achievements-filter" data-filter="${kind}" aria-pressed="${state.achievementsFilter === kind}">${esc(label)}<span class="achievements-count">${count(kind)}</span></button>`).join('')}
      </div>
      ${spoilers ? `<button type="button" class="btn sm" data-action="achievements-reveal" aria-pressed="${state.achievementsRevealed}">${tx('Show hidden')}</button>` : ''}
      <input type="search" id="achievements-search" value="${esc(state.achievementsSearch)}" placeholder="${tx('Search achievements…')}" aria-label="${tx('Search achievements…')}" />
    </div>
    <div id="achievements-results">${listHtml()}</div>
  </div>`
}

async function runAchievementAction(name: string, button?: HTMLButtonElement): Promise<void> {
  switch (name) {
    case 'achievements-refresh':
      return refreshAchievements()
    case 'achievements-filter':
      state.achievementsFilter = (button?.dataset.filter as AchievementFilter | undefined) ?? 'all'
      break
    case 'achievements-reveal':
      state.achievementsRevealed = !state.achievementsRevealed
      break
  }
  redraw()
}

const achievementsPage: Page = { render }

export { achievementsPage, refreshAchievements, runAchievementAction, searchAchievements }
