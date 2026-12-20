import { listen, type UnlistenFn } from "@tauri-apps/api/event";

import type {
  DataChangedEvent,
  GameLogEvent,
  GameStateEvent,
  P2pStatusEvent,
  TaskProgress,
} from "./types";

/** Подписка на событие backend `data-changed`. Возвращает функцию отписки. */
export function onDataChanged(handler: (event: DataChangedEvent) => void): Promise<UnlistenFn> {
  return listen<DataChangedEvent>("data-changed", (event) => handler(event.payload));
}

export function onTaskProgress(handler: (progress: TaskProgress) => void): Promise<UnlistenFn> {
  return listen<TaskProgress>("task-progress", (event) => handler(event.payload));
}

export function onGameLog(handler: (event: GameLogEvent) => void): Promise<UnlistenFn> {
  return listen<GameLogEvent>("game-log", (event) => handler(event.payload));
}

export function onGameState(handler: (event: GameStateEvent) => void): Promise<UnlistenFn> {
  return listen<GameStateEvent>("game-state", (event) => handler(event.payload));
}

export function onP2pStatus(handler: (event: P2pStatusEvent) => void): Promise<UnlistenFn> {
  return listen<P2pStatusEvent>("p2p-status", (event) => handler(event.payload));
}
