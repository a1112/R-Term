import { afterEach, expect, it, vi } from 'vitest';
import { HiddenRenderers } from './hidden-renderers';

afterEach(() => vi.useRealTimers());

it('cancels disposal on return and gives each hiding its own deadline', () => {
  vi.useFakeTimers();
  const dispose = vi.fn();
  const cache = new HiddenRenderers<string>(dispose);
  cache.keep('one', 100);
  vi.advanceTimersByTime(2000);
  cache.forget('one');
  cache.keep('one', 100);
  vi.advanceTimersByTime(2000);
  expect(dispose).not.toHaveBeenCalled();
  vi.advanceTimersByTime(500);
  expect(dispose.mock.calls).toEqual([['one']]);
  expect(vi.getTimerCount()).toBe(0);
});

it('evicts the oldest hidden pane for both count and pixel limits', () => {
  vi.useFakeTimers();
  const dispose = vi.fn();
  const cache = new HiddenRenderers<string>(dispose);
  cache.keep('one', 100);
  cache.keep('two', 4_000_000);
  cache.keep('three', 2_000_000);
  cache.keep('four', 7_000_000);
  cache.keep('too big', 9_000_000);
  cache.keep('empty', 0);
  expect(dispose.mock.calls).toEqual([['one'], ['two'], ['three'], ['too big'], ['empty']]);
  cache.clear();
  expect(dispose.mock.calls.at(-1)).toEqual(['four']);
  expect(vi.getTimerCount()).toBe(0);
});

it('never disposes an active or closed pane on backgrounding', () => {
  vi.useFakeTimers();
  const dispose = vi.fn();
  const cache = new HiddenRenderers<string>(dispose);
  cache.keep('activated', 100);
  cache.keep('closed', 100);
  cache.forget('activated');
  cache.forget('closed');
  cache.keep('hidden', 100);
  cache.clear();
  vi.runAllTimers();
  expect(dispose.mock.calls).toEqual([['hidden']]);
});
