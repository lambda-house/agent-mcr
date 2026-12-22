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

/**
 * Keeps an error of a plugin's drawing to that plugin (MCR-685). Without it
 * React removes the whole window, and with it the Settings where the person
 * would switch the plugin off.
 */
export class Contained extends Component<ContainedProps, { owner: unknown; failed: boolean }> {
  state = { owner: this.props.owner, failed: false };

  static getDerivedStateFromProps(props: ContainedProps, state: { owner: unknown }) {
    return props.owner === state.owner ? null : { owner: props.owner, failed: false };
  }

  static getDerivedStateFromError() {
    return { failed: true };
  }

  componentDidCatch(error: unknown): void {
    this.props.onCrash(error);
  }

  render(): ReactNode {
    return this.state.failed ? this.props.fallback?.() : createElement(Draw, { draw: this.props.draw });
  }
}
