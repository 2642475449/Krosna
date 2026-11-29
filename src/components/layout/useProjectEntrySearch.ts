import { useEffect, useRef, useState } from "react";
import { searchProjectEntries } from "@/lib/api";
import type { ProjectEntrySearchResults } from "@/types";
import { buildRelativePath } from "./titleBarQuickSearchItems";

interface SearchReply {
  projectPath: string;
  query: string;
  filesOnly: boolean;
  results: ProjectEntrySearchResults;
  failed: boolean;
}

const NO_RESULTS: ProjectEntrySearchResults = { entries: [], total: 0 };

export function useProjectEntrySearch(projectPath: string | undefined, input: string, filesOnly = false) {
  const trimmed = input.trim();
  const query = (projectPath ? buildRelativePath(projectPath, trimmed) : trimmed).replaceAll("\\", "/");
  const [reply, setReply] = useState<SearchReply | null>(null);
  const inFlight = useRef<{ projectPath: string; done: Promise<void> } | null>(null);

  useEffect(() => {
    if (!projectPath || !query) {
      setReply(null);
      if (!projectPath) inFlight.current = null;
      return;
    }
    let current = true;
    let retryTimer: number | undefined;
    // 空闲时立即查；索引忙时，让最后一次输入接着查，跳过中间词。
    const search = () => {
      if (!current) return;
      const done = searchProjectEntries(projectPath, query, filesOnly).then(
        (results) => { if (current) setReply({ projectPath, query, filesOnly, results, failed: false }); },
        (error: unknown) => {
          if (!current) return;
          if ((error instanceof Error ? error.message : String(error)) === "search-index-building") {
            // The native wait timed out during discovery. Rejoin it with the same input.
            retryTimer = window.setTimeout(search, 0);
          } else {
            setReply({ projectPath, query, filesOnly, results: NO_RESULTS, failed: true });
          }
        },
      );
      inFlight.current = { projectPath, done };
      void done.then(() => {
        if (inFlight.current?.done === done) inFlight.current = null;
      });
    };
    if (inFlight.current?.projectPath === projectPath) void inFlight.current.done.then(search);
    else search();
    return () => { current = false; window.clearTimeout(retryTimer); };
  }, [projectPath, query, filesOnly]);

  const currentReply = projectPath && query &&
    reply?.projectPath === projectPath && reply.query === query && reply.filesOnly === filesOnly
    ? reply : null;
  const pending = Boolean(projectPath && query && !currentReply);
  const [slow, setSlow] = useState(false);
  useEffect(() => {
    setSlow(false);
    if (!pending) return;
    const timer = window.setTimeout(() => setSlow(true), 200);
    return () => window.clearTimeout(timer);
  }, [pending, projectPath]);

  return {
    ...(currentReply?.results ?? NO_RESULTS),
    pending,
    showLoading: pending && slow,
    failed: currentReply?.failed ?? false,
  };
}
