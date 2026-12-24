/**
 * Decoupled pub/sub bridge for inline ghost-text suggestions in the main composer.
 * Producers (such as the experimental Blueprint Observer) publish a suggestion keyed
 * by `taskId`; `Composer` renders it only when its draft is empty and lets the user
 * accept with `Tab` (copying into the real draft without sending) or dismiss with `Esc`.
 */

export interface ComposerGhostSuggestion {
  readonly taskId: string
  readonly id: string
  readonly text: string
  readonly reason?: string | undefined
  readonly onAccept?: (() => void) | undefined
  readonly onDismiss?: (() => void) | undefined
}

const GHOST_EVENT = 'composer:ghost-suggestion'
const suggestions = new Map<string, ComposerGhostSuggestion>()

export function getComposerGhost(taskId: string): ComposerGhostSuggestion | undefined {
  return suggestions.get(taskId)
}

export function setComposerGhost(next: ComposerGhostSuggestion): void {
  const prev = suggestions.get(next.taskId)
  if (prev && prev.id === next.id && prev.text === next.text && prev.reason === next.reason) {
    // Keep latest callbacks without triggering unnecessary re-renders.
    suggestions.set(next.taskId, next)
    return
  }
  suggestions.set(next.taskId, next)
  window.dispatchEvent(new CustomEvent(GHOST_EVENT, { detail: { taskId: next.taskId } }))
}

export function clearComposerGhost(taskId: string, expectedId?: string): void {
  const current = suggestions.get(taskId)
  if (!current) return
  if (expectedId && current.id !== expectedId) return
  suggestions.delete(taskId)
  window.dispatchEvent(new CustomEvent(GHOST_EVENT, { detail: { taskId } }))
}

export function subscribeComposerGhost(taskId: string, listener: () => void): () => void {
  const handler = (event: Event) => {
    const detail = (event as CustomEvent<{ taskId?: string }>).detail
    if (!detail?.taskId || detail.taskId === taskId) listener()
  }
  window.addEventListener(GHOST_EVENT, handler)
  return () => window.removeEventListener(GHOST_EVENT, handler)
}
