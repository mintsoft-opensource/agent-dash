/** The part of `localStorage` the stores use, so the migration can be tested without a browser. */
export type KeyValueStore = Pick<Storage, 'getItem' | 'setItem' | 'removeItem'>;

/**
 * Reads a stored value by its key. The app was first called agent-gui and kept its values under `agent-gui.*`:
 * when only that old key exists, its value moves to the new key once and the old key is removed.
 */
export function readStored(store: KeyValueStore, key: string, legacyKey: string): string | null {
  const value = store.getItem(key);
  if (value !== null) return value;
  const legacy = store.getItem(legacyKey);
  if (legacy === null) return null;
  try {
    store.setItem(key, legacy);
    store.removeItem(legacyKey);
  } catch {}
  return legacy;
}
