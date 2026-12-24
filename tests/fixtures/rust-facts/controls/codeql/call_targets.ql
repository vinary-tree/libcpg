/**
 * @name Static call targets
 * @description Every call in the source with the name of the definition
 *              CodeQL resolves it to, for comparison with the compiler's
 *              call-resolution facts.
 * @kind table
 * @id local/static-call-targets
 */

import rust

from Call call, string target
where
  call.fromSource() and
  (
    target = call.getStaticTarget().getName().getText()
    or
    not exists(call.getStaticTarget()) and target = "<none>"
  )
select call.getLocation().getStartLine() as line, call.getLocation().getStartColumn() as column,
  call.getLocation().getEndLine() as endLine, call.getLocation().getEndColumn() as endColumn, target
order by line, column, endLine, endColumn
