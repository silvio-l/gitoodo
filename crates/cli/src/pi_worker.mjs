// A dispatcher worker releases its slot after retries and queued user messages finish.
export default function (pi) {
  let exitCode = 0;
  pi.on("agent_end", (event) => {
    const last = event.messages.findLast((message) => message.role === "assistant");
    exitCode = 0;
    if (last?.stopReason === "error") {
      // EX_TEMPFAIL lets the resolver wait for the provider before using its retry.
      exitCode =
        /connection error|econnreset|econnrefused|und_err_(?:body_timeout|headers_timeout|socket)|socket hang up|\b50[234] status code\b/i.test(
          last.errorMessage ?? "",
        )
          ? 75
          : 1;
    }
  });
  pi.on("agent_settled", (event, ctx) => {
    // Escape interrupts the answer so the person can edit and continue in the same UI.
    if (event.aborted || ctx.ui.getEditorText().trim()) return;
    // Pi exits explicitly with 0 after restoring the terminal.
    if (exitCode) {
      process.once("exit", () => {
        process.exitCode = exitCode;
      });
    }
    ctx.shutdown();
  });
}
