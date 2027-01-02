# CodeScope 1.12.0

Recommended Winc Git source for editor colors and updates: https://github.com/1xhh1/CodeScope-colors.git . Existing lite subscriptions stay on lite.

## Recent changes

- **1.12.0** Highlight matching names in a preview and inspect writes or data flow. Return to the exact line and column after a cross-file jump. Group callers and callees by folder, file or function prefix in both the graph and the list.
- **1.11.0** Click a C/C++ name in an eye preview to open its definition or declaration in Winc. Pin the graph to keep reading the same preview across files. Ambiguous names open a list of locations.
- **1.10.0** Large graphs refresh faster. Page through all callers and call sites beyond the first 80, or collapse while expansion is in progress. Rebuild older indexes once if macro calls are missing. Analysis adds C/C++ data flow and AI context. Trace sources and uses, choose related code and preview Markdown before copying it locally. Save and resume up to 12 reading sessions per workspace from Bookmarks. Check unsaved code and notes before sharing.
- **1.9.1** Separates the current cursor from saved bookmarks. Fold files, search by line and column, and use **With notes** to find annotated locations. Clearing all bookmarks now asks for confirmation.
- **1.9.0** Groups the panel into Calls, Analysis, Bookmarks and Project. Choose Trace in Calls to walk one branch at a time and return to any previous step.

- **1.8.1**: Complete function and macro eye previews. Function previews now show the full definition up to its closing brace (bounded to 400 lines) in open editor buffers and unopened workspace files, including CRLF/LF-normalized host reads. Macro previews show only the `#define` definition with continuation lines and recognize `#if`/`#ifdef`/`#elif`/`#else`/`#endif` boundaries, adding an adjacent condition guard only when directly next to the definition and never pulling in unrelated code.
- **1.8.0**: Call-graph evidence and analysis. Macro-expanded edges show `via MACRO` with the full expansion chain in the tooltip; filter callers/callees by file or folder, set a maximum depth, hide generated RTE/*_Cfg files, and export the loaded graph as Mermaid, Graphviz DOT or JSON. AUTOSAR Task, ISR, Alarm and Runnable roles are detected, cached and shown on graph nodes. Index cache diagnostics distinguish corrupt, unsupported, wrong-workspace, permission and size failures, persist skipped-file reasons and offer a primary rebuild card. Bookmarks 2.0 adds context re-anchoring after edits, grouping by file, search and JSON export/import. Unified card hierarchy and empty/loading/error states across diagnostics, bookmarks, reports and the graph workspace.
- **1.7.2**: Call-graph macro expansion at call sites. A statement such as `SchM_Enter_Can_CAN_EXCLUSIVE_AREA_1();` defined as `SuspendAllInterrupts()` now contributes the real function edge and incoming callers across files while keeping the macro node. Resolves object-like and function-like, nested and conditional macros from workspace headers.
- **1.7.1**: Redesigned bookmarks and notes. Bookmarks now capture the exact cursor file, line and column instead of the call-graph center function, with a dedicated Bookmarks card showing the current cursor target, source line, inline note editing and precise jumps. Toggle a bookmark at the cursor with **Ctrl+Alt+B**; existing function bookmarks and notes are merged automatically. Improved AUTOSAR macro-wrapped function recognition for custom uppercase return-type wrappers, task/function-name wrappers and declarations, so the call graph tracks the real function across files.
- **1.7.0**: Added Ctrl+Alt+L to toggle the locked call graph. Added workspace notes with editable text, per-function persistence, open, edit and delete actions.
- **1.6.1**: Variable reference rows now link to the owning function graph and entry chain. Added conservative callback candidates for function-pointer assignments, callback registrations and interface-table writes, with the static evidence shown beside each candidate. Fixed C/C++ struct variable, pointer, array, nested-member and cross-file field navigation, including same-name field isolation by owner type.
- **1.5.2**: Added the in-plugin Changelog document and recent-version summary.
- **1.5.1**: Fixed conditional graph refresh dropping an in-flight or visible preview when file reads finish after filtering; locked graphs keep remaining expanded branches and previews.
- **1.5.0**: Filled active eye preview with click-to-close, per-call-site cycling and Definition return, independent auto-preview frame toggle, and editor-colors edition as default recommendation.
- **1.4.1**: Preserve expanded branches across pinned navigation and filter refreshes; Collapse all returns to direct calls and Expand all walks the current reachable graph.
- **1.4.0**: Exact matching by default for symbol search and outline; definition file and line above the graph; whole-graph collapse, depth and call-site details.
- **1.3.0**: Redesigned variable and reference views with clickable types, hidden unresolved C library calls and callback candidates.

Click a name in a C/C++ preview to open it in Winc. The selected occurrence is dark green. Matching occurrences in the same scope are light green. Use **Writes** to include both assignments and updates, **Flow** to trace a variable, or **Preview** to inspect a function. Unlock to use **Center**.

The new **Back to** and **Forward** controls above the toolbar revisit the exact file, line and column, separately from function history. Up to 96 positions are kept until the page closes or the workspace changes.

In **Calls → Display, filter and expand**, group direct callers and callees by **Folder**, **File** or **Prefix**. The default is **Off**. Type comma-separated prefixes and press Enter for longest-prefix matching, or leave the field blank to split names at the first underscore. Fold a group without losing its branches. **Collapse all** restores direct calls. The workspace remembers the grouping mode and prefix rules.

Click a C/C++ name in the source preview to open its definition or declaration in Winc. Hover to underline a name. If several locations match, choose one in the panel. If no match is available, Winc opens the occurrence you clicked. Lock the graph with Ctrl+Alt+L to keep its center while browsing.

Click an eye to preview. The active eye is filled. Click it again to close, or choose another eye. Use Call site to inspect each occurrence and Definition to return without moving the editor. The checked frame indicates auto preview.

Open the common parent folder of all related source trees in Winc. Place the cursor on a C, C++ or Rust identifier and click the **CodeScope icon** in the tab bar. You can also press **Ctrl+Alt+G** or **Ctrl+F9**, or right-click in the editor and choose **CodeScope · Toggle Panel**. If Winc hides the panel in a narrow window, try widening the window.

Hover over an icon for its name and action. Select **Folders** and check the top-level folders containing headers and implementations. Click a name or its checkbox to include that folder and its descendants. Select **Entire workspace** to include files at the root. The database with a plus sign applies the selection and starts indexing. The check mark only applies the selection, the minus clears it and the close button cancels. The progress bar shows files processed, total files and percentage.

Select a variable to see its type, location and highlighted source. The outline and source scroll independently. The symbol name and actions stay above the code. **Read/write** groups matches by file and shows the enclosing function, source line and column. Click a match to jump.

The graph and list hide unresolved C library calls such as printf, memcpy and sqrtf. Visible project definitions, macros and recognized member calls remain visible. Name matching may hide identically named external functions. Existing indexes work. Rebuild once to capture member-call qualifiers missing from older indexes.

Version 0.3.8 shares indexed names and paths, streams cache writes and limits concurrent parsing of large files. The compact index stays available to shortcuts when you close the panel. Changing workspaces releases it.

## Search symbols and preview definitions

**After upgrading from 0.3.x, rebuild each workspace index once** to include types, variables and constants. Functions in the old index remain searchable. You can use the file outline immediately. Searching, opening the panel and saving a file never trigger a workspace scan.

1. Click **Project symbols** (magnifier). With an empty query it first lists symbols in the current file; type to search the whole project. Choose **Contains** and enter `power cycle(` to find both `PowerCycle` and `CyclePower`. Click a result or press ↑ or ↓ in the search field to preview it. Press Enter or click **Open source** to jump. Press Esc in the field to return to the previous section. Selecting a function definition updates the graph unless you have locked its center.
2. **File outline** follows the active buffer, including unsaved edits. Sort by line, name, function length or kind. Collapse groups in the kind view. `#if ×2` indicates two nested conditions. The outline and project search keep separate filters.
3. Enable **Auto preview** and rest the caret on a function, variable or type. Local variables take precedence within their scope. Click the underlined type name if the type has a unique match. The eye inside the four corners toggles automatic previews. Choose a path and line in the preview to compare multiple matches without jumping. While project search is open, the selected result takes priority over cursor previews.

Project symbols and the outline default to **Exact**. Exact and **Prefix** are case sensitive. A miss stays empty. **Contains** matches space-separated fragments in any order, ignoring case. Use the drop-down on narrow panels. A leading question mark switches to a case-insensitive regular expression. Use `Power(` for function definitions and prototypes, `#MAX` for macros, `@Motor` for types, `$config` for file-level variables and `?^Read.*Temp$` for a regular expression. Select **Files** to search by filename. Queries allow up to 512 bytes. Project search lists up to 500 matches in pages of 100.

Local variables stay in memory for the active editor. Type links rely on explicit declarations. Complex member access, overloads and conditional code may need manual verification.

## Find a function

Use the four-corner button at the end of either toolbar to maximize the call graph or details inside CodeScope. Press it again to restore both sections with the same pin, expanded nodes and preview. An amber pin marks the locked center. A teal accent and a ring around the eye mark the inspected node. The eye shows the symbol name, kind, location and numbered source lines with the target highlighted.

Maximize the graph to fit more rows as the panel grows. Long names can wrap to two lines. Hover for the full identifier. Use the arrows beside a column heading to change pages. In a layered graph, each page repeats the parents of branches that continue from the previous page. The eye opens a scrollable preview above the graph. Close it to restore the space.

**Calls** opens the graph. Select **Trace** and choose a caller or callee to preview its definition. Use **Back** or select a name in the path to return. **Graph** or **List** restores your original view. The pin (Ctrl+Alt+L) holds the center while you visit other files. A filled eye marks the selected preview. The checked frame indicates automatic preview.

Open **Project** for symbols, outline, indexing, C/C++ macros, history, help and the installed edition. In narrow panels, **Inspect** and **Saved** are short labels for Analysis and Bookmarks.

## Go to variables, types and members

Place the caret on a C/C++ function, macro, global or local variable, struct/type or member name and press **Ctrl+Alt+D**, or choose **CodeScope · Go to Definition / Switch Function Declaration**. Global variables prefer their same-file or implementation definition; types resolve to the struct or typedef; `object.member` and `pointer->member` resolve by the variable type to the field declaration. Function calls go to the definition when available, falling back to a declaration. At a definition, press the shortcut to open the declaration and again to return. With multiple matches, an open CodeScope panel shows a candidate card; click a row to jump or the close button to dismiss. A closed panel falls back to Winc's candidate picker. Winc 0.4.0's plugin API has no cursor-anchored hover layer, so no popup is drawn at the mouse. A missing target displays a notice.

## Inspect a C or C++ macro

1. Place the caret on a macro at its use site. Open CodeScope or select **Refresh graph**. Turn on **Follow cursor** to update the panel as you move.
2. The link above the original `#define` opens its definition. If there are several, use **View** to inspect each candidate or click its path to jump.
3. **Expansion preview** shows the replacement with arguments substituted. For example, with `#define LIMIT 95U` and `#define HOT(x) ((x) > LIMIT)`, selecting `HOT(temp + 1)` shows `((temp + 1) > 95U)`. Nested macros, line continuations, common uses of `#`, `##` and variadic arguments are supported. Limits on recursion, files and output keep previews responsive.

**Ctrl+Alt+D** and the **CodeScope · Go to Definition / Switch Function Declaration** context command work in C/C++ even when the panel is closed. Place the caret on the name or select the entire name. Filter duplicate definitions by file or folder. Winc's native navigation shortcuts remain unchanged.

## Trace calls and references

The file and line above the graph link to the center definition. Locking the graph keeps this location stable. Use the funnel button and toggle **Show source file** to change the workspace preference.

**Collapse all** keeps the center and its direct callers and callees. **Expand all** follows every resolvable branch from the center using the current directions and filters. The 1–4 level preset controls the initial view. Page through the diagram, list, trace and site chooser to see all matches. Expansion stops at recursion or depth 8. Once automatic expansion reaches 8,192 branches, it finishes the current group. Use + to open further branches manually. Locked graphs keep their expanded paths during cross-file navigation and background condition checks. Use the inward and outward chevrons next to Current or Locked, or the funnel menu above the graph. Stock Winc 0.4.0 only offers Copy Image when right-clicking an image.

**Call sites** lists direct calls in source order, including repeated calls. Click a snippet to open the call, or a resolved name to open its definition. A separate line identifies macro expansions. Close the report and choose Calls to return to the graph.

Use Back and Forward to revisit functions. The filter menu lets you exclude names and prefixes, hide macros, avoid duplicate expansion and choose 1–4 levels. Open **Analysis** for **Read/write**, **Call path**, **Entry points**, **Call sites** and **Callbacks**. Read/write is also available from the preview and Project symbols pages. Place the cursor on a variable or select a symbol, then use **Read/write** to inspect definitions, reads and writes. The report counts and filters each category; click a result to jump. Indirect calls, aliases, overloads and macros can make static analysis incomplete.

Open History to revisit functions. In **Bookmarks**, check the file and position at the top, type an optional note, then press Enter or click **Add bookmark**. **Ctrl+Alt+B** toggles the bookmark at the editor cursor. If you move the cursor, click refresh to load the new position and its note.

Under **Saved**, click a file heading to fold it or click a bookmark row to jump to its line and column. Use the pencil to edit a note, Enter to save, or Esc to cancel. Search by symbol, file, location or note. Combine terms such as `AppCtrl L173:79` with **With notes**. Esc in the search box restores the previous file folds. **Clear all** asks before deleting every bookmark in the workspace, including filtered ones. Import and export use JSON.

Each authorized workspace keeps up to 200 bookmarks, 160 visits, graph preferences and three profiles locally. Old function bookmarks and notes migrate automatically.

## Check conditional code

Select **Defines**, enter e.g. `DEBUG=1; BOARD=2; -USIMULATOR`, and open **#if branches**. Use A, B and C to save three profiles per authorized workspace. Turn on graph filtering beside the profiles to exclude inactive calls in the graph and path search. `-U` means explicitly undefined. Unknown symbols stay unknown. Use the arrows to switch guards or page through lines. Click a line number to navigate.

- **✓** marks active code, **−** marks inactive code and **?** marks uncertain code.
- Both editions include this panel. The **editor-colors** edition adds **Dim code** and **Clear tint**. It uses the theme's comment style for inactive lines. After editing, select **Refresh graph** to reapply the overlay.
- Only the editor-colors edition subscribes to C/C++ document events. Winc can start it on file open. Neither edition starts a workspace scan automatically. Install only one edition at a time.

These are local previews. CodeScope does not run a compiler, follow the complete include chain or import build settings. Check complex expansions and target-specific arithmetic against your build.

## Read the call graph

Arrows run from callers through the current function to callees. Narrow panels stack the same groups vertically. Click a name to open its definition, a line to visit the call site, or the eye for a preview. Use **+** and **−** to expand and collapse. **Lock** keeps the graph centered while browsing. Switch to **List** or revisit a branch in **History**. Unresolved names lead to their use sites. Nodes marked `#define` represent macros.

## Index and privacy

**Refresh graph** reads the current buffer, including unsaved changes. Use the double arrows after source or branch changes. Save updates are optional and apply while the plugin is running. Use **Rebuild index** if both file sizes and timestamps were preserved. **Stop** cancels the scan and retains the previous index. Collapsing the panel may leave a scan or cursor tracking active. Use **Stop following** when finished.

Up to six workers parse files in parallel. The index covers the local workspace, excluding links, common build directories and backup directories. Source files are limited to 2 MiB and UTF-8. A legacy header with ASCII code and non-ASCII comments can also be read. Ambiguity, overloads, indirect calls and build conditions may affect matches. CodeScope stores symbol names, paths, calls and positions in `<project>.codescope/index.json` beside the opened project; older `%LOCALAPPDATA%\CodeScope\indexes` caches are read and migrated automatically. It never caches source text or edits project files.

Grant workspace access to enable cross-file queries and jumps. On Winc 0.4.0 CodeScope uses the running editor's local file-opening channel to avoid a new-tab crash. If unavailable, it reports the target location. CodeScope neither launches clangd nor changes Winc's language service settings.
