type Node = {
  type: string;
  value?: string;
  children?: Node[];
};

// 独立した MDX コメントだけを注釈に変える。コード例や通常のコメントはそのまま残す。
export function remarkMediaTodo() {
  return function visit(node: Node) {
    if (node.type === "mdxFlowExpression") {
      const match = node.value?.match(
        /^\s*\/\*\s*MEDIA-TODO\s+(image|video)\s+(\S+)\s+—\s+(.+?)\s*\*\/\s*$/s,
      );
      if (!match) return;
      const [, kind, id, description] = match;
      Object.assign(node, {
        type: "mdxJsxFlowElement",
        name: "Callout",
        attributes: [
          { type: "mdxJsxAttribute", name: "type", value: "idea" },
          { type: "mdxJsxAttribute", name: "title", value: `MEDIA-TODO · ${kind} · ${id}` },
        ],
        children: [{ type: "text", value: description }],
      });
    } else {
      node.children?.forEach(visit);
    }
  };
}
