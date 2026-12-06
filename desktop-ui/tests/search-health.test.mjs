import test from 'node:test';
import assert from 'node:assert/strict';
import { searchHealth } from '../src/search-health.ts';

test('distinguishes a stale snapshot from a stalled worker and an ordinary wait', () => {
    assert.equal(searchHealth(4_999, 0), null);
    assert.equal(searchHealth(5_000, 600_000), 'Связь с поиском потеряна');
    assert.equal(searchHealth(0, 599_999), null);
    assert.equal(searchHealth(0, 600_000), 'Фоновый поиск не отвечает');
    assert.equal(searchHealth(0, null), null);
});

test('a window that was not running (locked or sleeping Mac) counts the silence from when it runs again', async () => {
    const { replyBaseline } = await import('../src/search-health.ts');
    // Ticks every 500 ms: the last reply stands.
    assert.equal(replyBaseline(1_000, 1_400, 1_900), 1_000);
    // No tick for 40 minutes: the silence is the window's own, not the search's.
    assert.equal(replyBaseline(1_000, 1_400, 2_401_400), 2_401_400);
    assert.equal(searchHealth(2_401_400 - replyBaseline(1_000, 1_400, 2_401_400), 0), null);
});
