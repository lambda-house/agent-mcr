// @vitest-environment happy-dom
import { act } from 'react';
import { createRoot, type Root } from 'react-dom/client';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { SettingsDialog, shortcutsTab, type SettingsTab } from './index';

let host: HTMLDivElement;
let root: Root;
beforeEach(() => {
  Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true });
  host = document.createElement('div');
  document.body.appendChild(host);
  root = createRoot(host);
});
afterEach(() => { act(() => root.unmount()); host.remove(); });

const tab = (id: string, group: string, order?: number): SettingsTab => ({ id, label: id, group, order, render: () => <p data-tab={id}>{id} content</p> });

describe('the Settings dialog', () => {
  it('targets a tab on each shortcut open and still allows normal navigation', () => {
    const tabs = [tab('general', 'App'), tab('roles', 'App')];
    const show = (open: boolean, initialTab?: string) =>
      act(() => root.render(<SettingsDialog open={open} initialTab={initialTab} tabs={tabs} onClose={() => {}} />));
    const active = () => host.querySelector('[aria-current="page"]')?.textContent;
    show(false);
    for (let i = 0; i < 2; i++) {
      show(true, 'roles');
      expect(active()).toBe('roles');
      act(() => host.querySelector<HTMLButtonElement>('.settings-nav-item')!.click());
      expect(active()).toBe('general');
      show(false);
    }
    show(true);
    expect(active()).toBe('general');
  });

  it('lists the tabs by group and order, and shows the chosen one', () => {
    const tabs = [tab('folders', 'Documents', 41), tab('appearance', 'Application', 10), tab('documents', 'Documents', 40), tab('updates', 'Application', 90)];
    act(() => root.render(<SettingsDialog open onClose={() => {}} tabs={tabs} />));
    const sidebar = () => [...host.querySelectorAll('.settings-sidebar > *')].map((e) => e.textContent);
    expect(sidebar()).toEqual(['Application', 'appearance', 'updates', 'Documents', 'documents', 'folders']);
    expect(host.querySelector('[data-tab]')?.getAttribute('data-tab')).toBe('appearance');
    act(() => [...host.querySelectorAll<HTMLButtonElement>('.settings-nav-item')].find((b) => b.textContent === 'folders')!.click());
    expect(host.querySelector('[data-tab]')?.getAttribute('data-tab')).toBe('folders');
    expect(host.querySelector('.settings-nav-item.active')?.textContent).toBe('folders');
  });

  it('resizes around the centre and resets without closing', () => {
    const close = vi.fn();
    act(() => root.render(<SettingsDialog open onClose={close} tabs={[tab('a', 'G')]} />));
    const box = host.querySelector<HTMLElement>('.settings-modal')!;
    Object.defineProperties(box, { offsetWidth: { value: 860, configurable: true }, offsetHeight: { value: 620, configurable: true } });
    const grip = host.querySelector<HTMLElement>('.settings-resize')!;
    grip.setPointerCapture = vi.fn();
    const point = (type: string, clientX: number, clientY: number) => act(() => {
      grip.dispatchEvent(new PointerEvent(type, { bubbles: true, isPrimary: true, pointerId: 1, clientX, clientY }));
    });
    point('pointerdown', 800, 600);
    point('lostpointercapture', 800, 600);
    expect(localStorage.getItem('workbench.settings.size')).toBeNull();
    point('pointerdown', 800, 600);
    point('pointermove', 850, 580);
    expect([box.style.width, box.style.height]).toEqual(['960px', '580px']);
    Object.defineProperties(box, { offsetWidth: { value: 960 }, offsetHeight: { value: 580 } });
    point('lostpointercapture', 850, 580);
    point('pointermove', 900, 600);
    expect(box.style.width).toBe('960px');
    act(() => { grip.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key: 'ArrowRight' })); });
    expect(box.style.width).toBe('992px');
    expect(JSON.parse(localStorage.getItem('workbench.settings.size')!)).toEqual({ width: 992, height: 580 });
    act(() => { grip.dispatchEvent(new MouseEvent('dblclick', { bubbles: true })); });
    expect(box.style.width).toBe('');
    expect(localStorage.getItem('workbench.settings.size')).toBeNull();
    expect(close).not.toHaveBeenCalled();
  });

  it('keeps the other saved dimension on arrow resize in a small window', () => {
    localStorage.setItem('workbench.settings.size', '{"width":1600,"height":1200}');
    act(() => root.render(<SettingsDialog open onClose={vi.fn()} tabs={[tab('a', 'G')]} />));
    const box = host.querySelector<HTMLElement>('.settings-modal')!;
    Object.defineProperties(box, { offsetWidth: { value: 1168 }, offsetHeight: { value: 768 } });
    const grip = host.querySelector<HTMLElement>('.settings-resize')!;
    const press = (key: string) => act(() => { grip.dispatchEvent(new KeyboardEvent('keydown', { bubbles: true, key })); });
    press('ArrowLeft');
    expect(JSON.parse(localStorage.getItem('workbench.settings.size')!)).toEqual({ width: 1136, height: 1200 });
    press('ArrowUp');
    expect(JSON.parse(localStorage.getItem('workbench.settings.size')!)).toEqual({ width: 1136, height: 736 });
    localStorage.removeItem('workbench.settings.size');
  });

  it('restores a saved size after a remount and ignores corrupt dimensions', () => {
    const mount = (key: string) => {
      act(() => root.render(<SettingsDialog key={key} open onClose={vi.fn()} tabs={[tab('a', 'G')]} />));
      return host.querySelector<HTMLElement>('.settings-modal')!.style;
    };
    localStorage.setItem('workbench.settings.size', '{"width":920,"height":680}');
    expect(mount('saved').width).toBe('920px');
    localStorage.setItem('workbench.settings.size', '{"width":-10,"height":"invalid"}');
    expect(mount('broken').height).toBe('');
    localStorage.removeItem('workbench.settings.size');
  });

  it('closes on Escape, and is not there closed', () => {
    const onClose = vi.fn();
    act(() => root.render(<SettingsDialog open onClose={onClose} tabs={[tab('a', 'G')]} />));
    act(() => { window.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape' })); });
    expect(onClose).toHaveBeenCalled();
    act(() => root.render(<SettingsDialog open={false} onClose={onClose} tabs={[tab('a', 'G')]} />));
    expect(host.querySelector('.settings-modal')).toBeNull();
  });

  it('lists the commands that have a key', () => {
    const menu = [{ label: 'File', items: [{ id: 'save', label: 'Save', shortcut: { mod: true, key: 's' }, run: () => {} }, { id: 'quiet', label: 'Quiet', run: () => {} }] }];
    act(() => root.render(<SettingsDialog open onClose={() => {}} tabs={[shortcutsTab(() => menu)]} />));
    expect(host.textContent).toContain('Save');
    expect(host.textContent).not.toContain('Quiet');
  });
});
