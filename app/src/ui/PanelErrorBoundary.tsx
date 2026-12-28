import { Component, type ErrorInfo, type ReactNode } from "react";
import { AlertTriangle, RotateCw, X } from "lucide-react";

type Props = {
  panelKey: string;
  panelType?: string;
  onClose?: () => void;
  children: ReactNode;
};

type State = {
  error: Error | null;
};

/**
 * Isolates runtime render errors to a single tile so a faulty panel never tears down
 * the entire tiling workspace or kills sibling PTY sessions.
 */
export class PanelErrorBoundary extends Component<Props, State> {
  state: State = { error: null };

  static getDerivedStateFromError(error: Error): State {
    return { error };
  }

  componentDidCatch(error: Error, info: ErrorInfo) {
    if (typeof console !== "undefined") {
      console.error(`[BinBox] Panel "${this.props.panelKey}" crashed:`, error, info.componentStack);
    }
  }

  componentDidUpdate(prevProps: Props) {
    if (prevProps.panelKey !== this.props.panelKey && this.state.error) {
      this.setState({ error: null });
    }
  }

  private handleRetry = () => {
    this.setState({ error: null });
  };

  render() {
    if (!this.state.error) {
      return this.props.children;
    }

    const label = this.props.panelType ? `${this.props.panelType} panel` : "panel";
    return (
      <div className="panel panel-error-boundary" role="alert">
        <div className="panel-error-card">
          <div className="panel-error-head">
            <AlertTriangle size={18} aria-hidden="true" />
            <strong>This {label} ran into an error</strong>
          </div>
          <p className="panel-error-msg">
            {this.state.error.message || "Unexpected rendering error."}
          </p>
          <div className="panel-error-actions">
            <button type="button" className="panel-error-btn primary" onClick={this.handleRetry}>
              <RotateCw size={13} aria-hidden="true" />
              <span>Retry panel</span>
            </button>
            {this.props.onClose && (
              <button type="button" className="panel-error-btn" onClick={this.props.onClose}>
                <X size={13} aria-hidden="true" />
                <span>Close panel</span>
              </button>
            )}
          </div>
        </div>
      </div>
    );
  }
}
