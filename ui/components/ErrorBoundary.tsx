'use client';

import { Component, type ErrorInfo, type ReactNode } from 'react';
import { button } from './ui';

interface Props {
  /** What failed, for the message: "The usage view". */
  name: string;
  children: ReactNode;
}

/** Keeps a rendering error inside one view, so the rest of the window stays usable. */
export class ErrorBoundary extends Component<Props, { error: Error | null }> {
  state: { error: Error | null } = { error: null };

  static getDerivedStateFromError(error: Error) {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    console.error(`${this.props.name} failed to render`, error, info.componentStack);
  }

  render() {
    const { error } = this.state;
    if (!error) return this.props.children;
    return (
      <div className="relative z-2 grid min-h-0 flex-1 place-content-center justify-items-center gap-3 p-6 text-center" role="alert">
        <p className="font-display text-base tracking-[0.2em] text-red">{this.props.name.toUpperCase()} STOPPED</p>
        <p className="max-w-[560px] text-[11.5px] break-words text-muted select-text">{error.message || String(error)}</p>
        <button className={button()} onClick={() => this.setState({ error: null })}>TRY AGAIN</button>
      </div>
    );
  }
}
