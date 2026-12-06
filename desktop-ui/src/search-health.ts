export type SearchHealth = 'Связь с поиском потеряна' | 'Фоновый поиск не отвечает';

export function searchHealth(snapshotIdleMs: number, workerIdleMs: number | null): SearchHealth | null {
    if (snapshotIdleMs >= 5_000) return 'Связь с поиском потеряна';
    // One browser step can legitimately use up to five minutes for navigation, plus preparation.
    if (workerIdleMs !== null && workerIdleMs >= 600_000) return 'Фоновый поиск не отвечает';
    return null;
}

/** The window checks every 500 ms; a much longer pause means the window itself was not running. */
const WINDOW_PAUSE_MS = 2_000;

/**
 * When the silence of the search starts counting: at its last reply, or, after the window itself was not running
 * (a locked or sleeping Mac), at the moment it runs again. Otherwise the pause is logged as a lost connection at
 * the time of the unlock, not when anything was lost.
 */
export function replyBaseline(lastReply: number, lastTick: number, now: number): number {
    return now - lastTick > WINDOW_PAUSE_MS ? Math.max(lastReply, now) : lastReply;
}
