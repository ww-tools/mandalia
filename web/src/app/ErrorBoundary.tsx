import { Component } from 'react';
import type { ErrorInfo, ReactNode } from 'react';
import { t } from '../words/index.ts';

interface Props {
  children: ReactNode;
  onHome: () => void;
}

/** A view that throws is replaced by a plain message; the frame and the other views keep working. */
export class ErrorBoundary extends Component<Props, { failed: boolean }> {
  override state = { failed: false };

  static getDerivedStateFromError(): { failed: boolean } {
    return { failed: true };
  }

  override componentDidCatch(error: Error, info: ErrorInfo): void {
    console.error(error, info.componentStack);
  }

  override render(): ReactNode {
    if (!this.state.failed) return this.props.children;
    return (
      <section className="ui-error" role="alert">
        <h2 className="ui-error__happened">{t('app.view.crashed.title')}</h2>
        <p className="ui-error__means">{t('app.view.crashed.body')}</p>
        <button
          type="button"
          className="ui-btn ui-btn--main"
          onClick={() => {
            this.setState({ failed: false });
            this.props.onHome();
          }}
        >
          {t('app.view.crashed.button')}
        </button>
      </section>
    );
  }
}
