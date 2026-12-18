# Links to tickets and commits

## What it does

- Agents name a ticket as `MCR-417`, a pull request as `#88`, a GitLab merge request as `!42` and a commit by its hash. With the person's Jira sites and each folder's repository set in Settings → Links, these short forms are links that open the browser (MCR-455).
- Links work in hosted terminals, Conversation (MCR-506), the cockpit, Live rows (MCR-457) and the Work pane. Journal support awaits MCR-458 in mdviewer-mj.
- `Rules::resolve` (`reference_links.rs`) and `referenceFor` (`utils/terminalLinks.ts`) are the same function twice. Both run the table in `src-tauri/src/reference_cases.json`: add a case there when you change one.

Owner's decisions (11 Dec 2026):

- A click only opens the browser. The app makes no request and holds no credentials (MCR-24, D3a).
- A bare `#N`, `!N` or hash belongs to the repository set for the session's folder.
- Agents learn the forms from `guide` and `whoami`. Nothing is typed into a terminal or added to a launch prompt.

## The setting

- Settings → Links stands behind the Beta feature `reference-links`, which counts as in use while something is set.
- `reference-links.json` in the config dir. Only the app writes it, through the service's `reference_links` op. It is read through `features::read_capped` and saved whole. A file that can't be read is never written over; one that is read and not valid is shown as its error, and a save replaces it.
- `validate` fails closed for the whole setting. An address is http(s) with no user, password, query or fragment and nothing that looks like a credential, and it is kept only as the URL parser writes it back, so there is no second spelling of a host. A project key opens one site.
- The file is the person's, like `features.json`: any program of theirs can write it, agents included. It is no wall and must not be described as one. What it can do is bounded: the terminal would open the same link if the agent printed the address itself, and the address shows under the mouse.
- "From a session…" sends a session id, never a path. The app runs `git remote -v` in that session's folder (`reference_links::remotes`) and passes on no user name, password or token from a remote. It saves nothing by itself, and it offers every remote, because `origin` isn't always the project meant.

## What a form opens

| Form | Opens |
|---|---|
| `KEY-N`, the key one of a site's | `<site>/browse/KEY-N` |
| `#N`, GitHub | `<url>/issues/N` (GitHub sends a pull request's number on to the pull request) |
| `#N` and `!N`, GitLab | `<url>/-/issues/N`, `<url>/-/merge_requests/N` |
| `owner/repo#N`; on GitLab `group/…/project#N` and `!N` | the same for that project, on the repository's host |
| 7 to 10 or 40 lower-case hex characters with a letter and a digit among them | `<url>/commit/<hash>`, on GitLab `<url>/-/commit/<hash>` |

- The text an agent prints never chooses the host. Only digits, a key that the setting names, hex and path parts enter the address, after the setting's own text.
- A first path part with a `.` is taken for a host and is no reference: `gitlab.com/group/app!3` would open on the setting's host. So a GitLab group whose name has a `.` isn't linked. Nor does this form work for a GitLab that lives below a path: it takes the host only.
- The repository is that of the longest folder that is the session's or above it, compared by path parts (`Settings::rules`, `rulesFor`). The file system is asked nothing. Known limit: on Windows, a folder in its verbatim form (`\\?\`) or in another case is another folder and gets no repository. Jira keys still link.
- A 12-character session id, a plain number and a hex word of letters only are no commit.

## In a terminal

- `referenceMatcher` builds one pattern that says where a reference may stand, and `referenceFor` decides whether it is one. With nothing set, no pattern is built.
- Keep every repeat in the pattern bounded, and let a path start only where no `.` stands before it. An unbounded part tried every split of a long line: one hover over 32,000 characters took 15 s in the web view.
- A reference stands alone: `mcr-407-ladder`, a path, `mcr:<id>`, `be6884b.rs` and `PR#88` stay plain text; `(MCR-417)` and `be6884b..c72d5e6` link. A form inside a web address belongs to the address.
- The link is underlined under the mouse only, so a stray `#2` costs nothing. A click goes the way of a web address (`webTarget`, then `open_external`).
- `useReferenceMatchers` keeps the same function for a folder until the setting changes, so that a terminal doesn't look at its links again.

In the Conversation view a form in a code block, or one split by markup, stays text. Forms link there whatever the feature switch says. A click there asks nothing first, unlike a terminal's (`webTarget`): the title shows the address.

## In the cockpit

A track's `refs`, an item's `ref` and a need's `refs` are agent text that becomes a click target, so the rules of MCR-97 hold (cockpit.md).

- A click sends ids, the `updated` stamp and an index, never its text or an address. `Cockpit::reference` finds the stored text, and refuses a stale stamp, a withdrawn publish, an answered need or a publisher that is gone. No MCP or agent tool reaches `cockpit_ref`.
- **The publisher's folder decides** which repository a short form means (for the root part, the Supervisor's), never the folder of whoever looks or of the track's lead. The setting is read with the store unlocked.
- A written `https://` address and a built one both pass `web_link`. So a repository on http, on a port or on a local host links in the terminal and stays text in the cockpit.
- `known`: the page of one issue (`/browse/KEY-N`, any project or query) on a Jira site the setting names, or at or below a project page it names on `PLAIN_HOSTS`. Any other page, or a guarded path, gets the stronger warning. `below` compares parsed parts, never text. Known limit: any program of the person's can write the setting, so it can make a site look known.
- The "where it goes" question always comes first and says when the agent wrote the address itself. The only agent text it shows is a short form and the publisher's name, both below the host; a written address appears only as the parser's parts.
- Each question, also for an entry's own link, has its own number (`AskedRefs`), opens once, and opens only while a fresh look-up gives the same link. So a setting rewritten in between opens nothing unseen, and two open questions can't swap addresses.
- `cockpitOpens` on the page only saves a click that would be refused. It is no check: the service decides.

## On a Live row

Live rows link requests, waits and work (`RowReferences.tsx`). Profile shows assignment and self-links before usage, even without transcript access. Other ticket and memory mentions are collapsed. Search includes tools too. A qualified change opens only for a matching configured provider. GitHub numbers use the issue route because issues and pull requests share a number space. The session folder determines the links.

- A Live row takes the terminal's rule, not the cockpit's: a plain click opens the link, and only a host outside ASCII is asked about. The same text stood in the session's terminal, where a plain click opens it too.
- The links sit outside the row's button, so that a click doesn't select the session.
- `HostedRow` draws no links: it is also the cockpit's lead row, the Journal's and the palette's, where a link would open without the cockpit's question.
- Accepted risk: a program of the person's that rewrites the setting can send a click on a row elsewhere, as it can a terminal's, with the address under the mouse. The cockpit asks first.

## Agents

- `whoami` carries `references` for the caller's folder (`Rules::describe`), made by `resolve` itself and read with the store unlocked. It is left out when nothing is set or the file can't be read.
- `PEER_GUIDE` has the rule: the short forms in the terminal and in a cockpit's `refs`, the full address wherever else the text goes. `PEER_NOTE`, the launch text, says nothing of it.
