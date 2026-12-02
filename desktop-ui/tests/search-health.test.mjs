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
