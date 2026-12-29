import { memo, useMemo, useState } from "react";

type Props = {
  content: string;
};

type DiffLine = {
  type: "add" | "del" | "hunk" | "meta" | "context";
  content: string;
  oldNum?: number;
  newNum?: number;
};

const INITIAL_DIFF_LIMIT = 4000;

export const DiffPreview = memo(function DiffPreview({ content }: Props) {
  const [showAll, setShowAll] = useState(false);
  const lines = useMemo(() => parseUnifiedDiff(content), [content]);
  const truncated = !showAll && lines.length > INITIAL_DIFF_LIMIT;
  const visibleLines = truncated ? lines.slice(0, INITIAL_DIFF_LIMIT) : lines;

  return (
    <div className="pv-diff">
      <div className="diff-table">
        {visibleLines.map((line, idx) => (
          <div key={idx} className={`diff-row ${line.type}`}>
            <span className="diff-num old">{line.oldNum ?? ""}</span>
            <span className="diff-num new">{line.newNum ?? ""}</span>
            <span className="diff-sign">
              {line.type === "add" ? "+" : line.type === "del" ? "-" : " "}
            </span>
            <span className="diff-code">{line.content}</span>
          </div>
        ))}
      </div>
      {truncated && (
        <div className="diff-more">
          <span>
            Showing {INITIAL_DIFF_LIMIT.toLocaleString()} of {lines.length.toLocaleString()} lines
          </span>
          <button type="button" className="ai-action-btn" onClick={() => setShowAll(true)}>
            Show remaining lines
          </button>
        </div>
      )}
    </div>
  );
});

const META_PREFIXES = [
  "diff --git",
  "index ",
  "--- ",
  "+++ ",
  "new file mode ",
  "deleted file mode ",
  "old mode ",
  "new mode ",
  "rename from ",
  "rename to ",
  "copy from ",
  "copy to ",
  "similarity index ",
  "dissimilarity index ",
  "Binary files ",
  "GIT binary patch",
];

function parseUnifiedDiff(diff: string): DiffLine[] {
  const rawLines = diff.split(/\r?\n/);
  // Bỏ dòng rỗng thừa ở cuối do newline kết thúc file gây ra.
  if (rawLines.length > 1 && rawLines[rawLines.length - 1] === "") {
    rawLines.pop();
  }
  const result: DiffLine[] = [];
  let oldLine = 1;
  let newLine = 1;
  let inHunk = false;

  for (const line of rawLines) {
    if (line.startsWith("@@")) {
      const match = line.match(/@@ -(\d+)(?:,\d+)? \+(\d+)(?:,\d+)? @@/);
      if (match) {
        oldLine = parseInt(match[1], 10);
        newLine = parseInt(match[2], 10);
      }
      inHunk = true;
      result.push({ type: "hunk", content: line });
      continue;
    }

    if (
      line.startsWith("\\ No newline") ||
      META_PREFIXES.some((prefix) => line.startsWith(prefix))
    ) {
      if (line.startsWith("diff --git")) inHunk = false;
      result.push({ type: "meta", content: line });
      continue;
    }

    if (!inHunk) {
      result.push({ type: "meta", content: line });
      continue;
    }

    if (line.startsWith("+")) {
      result.push({
        type: "add",
        content: line.slice(1),
        newNum: newLine++,
      });
    } else if (line.startsWith("-")) {
      result.push({
        type: "del",
        content: line.slice(1),
        oldNum: oldLine++,
      });
    } else {
      result.push({
        type: "context",
        content: line.startsWith(" ") ? line.slice(1) : line,
        oldNum: oldLine++,
        newNum: newLine++,
      });
    }
  }

  return result;
}
