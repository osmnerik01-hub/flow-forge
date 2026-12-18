// @vitest-environment jsdom
import { afterEach, describe, expect, it } from 'vitest';
import { cleanup, fireEvent, render, screen, waitFor } from '@testing-library/react';
import { randomUUID } from 'node:crypto';
import App from './App';

afterEach(cleanup);

function ensureUuid() {
  try {
    if (!globalThis.crypto?.randomUUID) {
      Object.defineProperty(globalThis.crypto, 'randomUUID', {
        value: randomUUID,
        configurable: true,
      });
    }
  } catch {
    // The environment already exposes a usable crypto implementation.
  }
}

describe('App editor flow', () => {
  it('creates a workflow, adds a node, runs it and shows the output', async () => {
    ensureUuid();
    localStorage.clear();
    render(<App />);

    fireEvent.click(screen.getByRole('button', { name: /new workflow/i }));
    fireEvent.click(await screen.findByRole('button', { name: 'UUID' }));
    fireEvent.click(screen.getByRole('button', { name: /run/i }));

    await waitFor(
      () => {
        const toast = document.querySelector('.toast');
        expect(toast?.textContent).toMatch(/Execution succeeded/);
      },
      { timeout: 8000 },
    );
    await waitFor(() => expect(document.querySelector('.output-card')).toBeTruthy());
  });
});
