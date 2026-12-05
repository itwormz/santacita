export type SearchHealth = 'Связь с поиском потеряна' | 'Фоновый поиск не отвечает';

export function searchHealth(snapshotIdleMs: number, workerIdleMs: number | null): SearchHealth | null {
    if (snapshotIdleMs >= 5_000) return 'Связь с поиском потеряна';
    // One browser step can legitimately use up to five minutes for navigation, plus preparation.
    if (workerIdleMs !== null && workerIdleMs >= 600_000) return 'Фоновый поиск не отвечает';
    return null;
}
