import { backend } from "../api";
import { useAppUpdateStatus, useDiagnostics } from "../api/queries";
import type { UpdateChannel } from "../bindings/UpdateChannel";
import { WEBSITE_DEMO } from "../lib/websiteDemo";

export interface BuildStatusProps {
  updateChannel: UpdateChannel;
}

/** Which app this is: the browser preview, a dev build, or an installed release. */
export function BuildStatus({ updateChannel }: BuildStatusProps) {
  const diagnostics = useDiagnostics();
  const updateStatus = useAppUpdateStatus();
  const previewTag =
    updateChannel === "preview" ? (
      <span className="status-preview-tag" title="Receiving builds from the Preview channel">
        Preview
      </span>
    ) : null;

  if (backend.kind === "mock") {
    // The website's embedded demo shows the app as it looks installed.
    if (WEBSITE_DEMO) return null;
    return (
      <span className="status-build-row">
        <span className="min-w-0 truncate status-mock">
          Browser preview · mock data, nothing is saved
        </span>
        {previewTag}
      </span>
    );
  }
  const build = diagnostics.data?.build;
  if (!build) return null;
  if (build.kind === "dev") {
    return (
      <span className="status-build-row">
        <span
          className="min-w-0 truncate status-build status-dev"
          title="pnpm dev: restarts on every code change, with its own database and worktrees"
        >
          Dev build
        </span>
        {previewTag}
      </span>
    );
  }
  return (
    <span className="status-build-row">
      <span
        className="min-w-0 truncate status-build status-release"
        title={`Installed app${build.commit === null ? "" : `, built from ${build.commit}`}`}
      >
        {updateStatus.data?.currentVersion
          ? `Version ${updateStatus.data.currentVersion}`
          : "Release"}
      </span>
      {previewTag}
    </span>
  );
}
