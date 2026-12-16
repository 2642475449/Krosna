import type { GitGraphCommitDetail } from "@/types";

// 滚动容器外的页脚始终可见。分页只看提交和展开文件占用的实际滚动高度。
export function nearGraphEnd(scrollTop: number, viewportHeight: number, totalHeight: number) {
  return viewportHeight > 0 && totalHeight > 0 &&
    scrollTop + viewportHeight >= totalHeight - 240;
}

// 同一提交的悬浮卡和文件列表复用请求。限制常驻详情，避免长时间浏览积累所有文件路径。
export function createGraphDetailCache() {
  const entries = new Map<string, Promise<GitGraphCommitDetail>>();
  return {
    clear: () => entries.clear(),
    load(oid: string, fetchDetail: () => Promise<GitGraphCommitDetail>) {
      const cached = entries.get(oid);
      if (cached) {
        entries.delete(oid);
        entries.set(oid, cached);
        return cached;
      }
      const request = fetchDetail();
      entries.set(oid, request);
      if (entries.size > 32) {
        const oldest = entries.keys().next();
        if (!oldest.done) entries.delete(oldest.value);
      }
      const discard = () => {
        if (entries.get(oid) === request) entries.delete(oid);
      };
      request.then((detail) => {
        if (detail.files.length > 500 || detail.body.length > 65536) discard();
      }, discard);
      return request;
    },
  };
}
