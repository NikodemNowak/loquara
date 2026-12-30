import { Component, type ReactNode } from "react";

import { errorDetail } from "../lib/errors";
import { translate } from "../lib/i18n/lang";
import { NoticeDetails } from "./Toast";

export class ErrorBoundary extends Component<
  { children: ReactNode },
  { failure?: { detail?: string } }
> {
  override state: { failure?: { detail?: string } } = {};

  static getDerivedStateFromError(error: unknown) {
    return { failure: { detail: errorDetail(error) } };
  }

  override componentDidCatch(error: unknown) {
    console.error(error);
  }

  override render() {
    if (this.state.failure) {
      return (
        <main className="error-boundary">
          <strong>{translate("errors.boundary.title")}</strong>
          <p>{translate("errors.unexpected")}</p>
          <NoticeDetails detail={this.state.failure.detail} />
          <button className="primary-button" onClick={() => window.location.reload()}>
            {translate("errors.boundary.reload")}
          </button>
        </main>
      );
    }
    return this.props.children;
  }
}
