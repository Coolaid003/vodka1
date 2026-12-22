import { invoke } from '@tauri-apps/api/core'

export interface Achievement {
  id: number
  name: string
  detail: string
  points: number | null
  percent: number
  goal: number | null
  unlocked: boolean
  unlockedAt: number | null
  secret: boolean
  platinum: boolean
  share: number | null
  rare: boolean
  missable: boolean
}

export interface Achievements {
  recorded: boolean
  unlocked: number
  list: Achievement[]
}

export const getAchievements = (dataDir: string, language: string) =>
  invoke<Achievements>('get_achievements', { dataDir, language })
