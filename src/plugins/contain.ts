import { Component, createElement, type ReactNode } from 'react';

interface ContainedProps {
  /** What the plugin registered: another one (a new version) is drawn afresh */
  owner: unknown;
  draw: () => ReactNode;
  /** Drawn instead once `draw`, or anything it drew, has thrown */
  fallback?: () => ReactNode;
  onCrash: (error: unknown) => void;
}

function Draw({ draw }: { draw: () => ReactNode }) {
  return draw();
}

/** Errors of the app's own UI, on their way out through the plugin's that it was drawn in */
const ofApp = new WeakSet<Error>();

class AppBoundary extends Component<{ children?: ReactNode }, { thrown: Error | null }> {
  state: { thrown: Error | null } = { thrown: null };

  static getDerivedStateFromError(error: unknown) {
    const thrown = error instanceof Error ? error : new Error(String(error));
    ofApp.add(thrown);
    return { thrown };
  }

  render(): ReactNode {
    if (this.state.thrown) throw this.state.thrown;
    return this.props.children;
  }
}

/** The app's own UI that a plugin draws inside its own: an error of it is not the plugin's. */
export const appDrawn = (draw: () => ReactNode): ReactNode => createElement(AppBoundary, null, createElement(Draw, { draw }));

interface ContainedState { owner: unknown; turn: number; failed: boolean; app: Error | null; redrawn: boolean }

/**
 * Keeps an error of a plugin's drawing to that plugin (MCR-685). Without it
 * React removes the whole window, and with it the Settings where the person
 * would switch the plugin off.
 */
export class Contained extends Component<ContainedProps, ContainedState> {
  state: ContainedState = { owner: this.props.owner, turn: 0, failed: false, app: null, redrawn: false };

  static getDerivedStateFromProps(props: ContainedProps, state: ContainedState): Partial<ContainedState> | null {
    if (props.owner !== state.owner) return { owner: props.owner, turn: state.turn + 1, failed: false, app: null, redrawn: false };
    // The app's error: all is drawn afresh, once. The next goes where it would without the plugin
    return state.app && !state.redrawn ? { turn: state.turn + 1, app: null, redrawn: true } : null;
  }

  static getDerivedStateFromError(error: unknown): Partial<ContainedState> {
    return ofApp.has(error as Error) ? { app: error as Error } : { failed: true };
  }

  componentDidCatch(error: unknown): void {
    if (!ofApp.has(error as Error)) this.props.onCrash(error);
  }

  render(): ReactNode {
    if (this.state.app) throw this.state.app;
    // By turn: a new version may call other hooks than the one before
    return this.state.failed ? this.props.fallback?.() : createElement(Draw, { key: this.state.turn, draw: this.props.draw });
  }
}
