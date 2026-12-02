import { invoke, isTauri } from '@tauri-apps/api/core'
import { getCurrentWindow } from '@tauri-apps/api/window'
import { open } from '@tauri-apps/plugin-dialog'
import type { History, LibraryItem, LibraryStatus, Playback, PlayRequest, Settings, Snapshot } from '../domain/types'
export const desktop = isTauri()
export const initialSettings: Settings = {server:'',autoplay:true}
export const api = {
  settings: () => desktop?invoke<Settings>('settings'):Promise.resolve(initialSettings),
  saveSettings: (value: Settings) => invoke<void>('save_settings',{value}),
  snapshot: () => desktop?invoke<Snapshot>('catalog_snapshot'):Promise.resolve<Snapshot>({mode:'local',items:[],sources:[]}),
  history: () => desktop?invoke<History[]>('history'):Promise.resolve<History[]>([]),
  forget: (key: string) => invoke<void>('forget_history',{key}),
  library: () => desktop?invoke<LibraryItem[]>('library'):Promise.resolve<LibraryItem[]>([]),
  saveLibrary: (id: string,status: LibraryStatus|null) => invoke<void>('save_library',{id,status}),
  play: ({key,title,media,restart}: PlayRequest) => invoke<void>('player_open',{request:{key,title,media,restart:restart??false}}),
  status: () => invoke<Playback>('player_status'),
  stop: () => desktop?invoke<void>('player_stop'):Promise.resolve(),
  control: (action: string,value: unknown=null) => invoke<void>('player_control',{action,value}),
  surface: (bounds: {x:number;y:number;width:number;height:number;scale:number}|null) => invoke<void>('player_surface',{bounds}),
  isFullscreen: () => getCurrentWindow().isFullscreen(),
  fullscreen: (value: boolean) => getCurrentWindow().setFullscreen(value),
  file: () => open({multiple:false,title:'Открыть видео',filters:[{name:'Видео',extensions:['mkv','mp4','webm','mov','avi','m4v','mpeg','mpg','ts','ogv','wmv','flv']}]}),
  subtitles: () => open({multiple:false,title:'Добавить субтитры',filters:[{name:'Субтитры',extensions:['srt','ass','ssa','vtt','sub']}]})
}
export function message(e: unknown) {return typeof e === 'string'?e:e instanceof Error?e.message:'Не удалось завершить действие.'}
