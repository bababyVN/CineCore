# From a search result to a reviewed cut

**A query, a web request, a video file and a selected trim are four different measurements.** Keep the receipts separate. The planner is deterministic and offline. It cannot tell whether an agent actually looked at a frame. The reviewer must be able to inspect the material and decline a bad match.

## Which tool does what?

| Stage | Input | Output to check |
| --- | --- | --- |
| `studio-plan` | Approved brief, blueprint and optional local vault | `folder`, `queue.json`, `video-queries.json` and `media_mix`. Always zero web searches. |
| `studio-discover` | Reviewed list of queries | `requests` counts attempts including errors. `--sweep` visits all reviewed jobs in bounded batches and writes pending work and chapter coverage. `video_queue` groups matched beats by landing page. No media. |
| `studio-acquire` | Local folder or reviewed picks for one discovery file | `receipt.json`, `bindings.json`, `vault.json` and `sources.json`. No trim approval. |
| `inspect-clip` | Local clip and source interval in seconds | Timestamped contact sheet and waveform. Review the frames and original sound as needed. |
| `studio-plan` then `studio-check` | Updated evidence, newly saved `solved.json` | Selected shots, missing duration, rights, audio and continuity checks. Only PASS opens Studio export. |

Use `cinecore_doctor` in MCP to see the connected profile. `plan` works offline. `studio` adds local inspection, explicit online search, acquisition and Studio export. After changing a generated configuration, reload it in the agent. No paid data service or cloud model is required for these commands.

For an agent that should not inspect the repository, run `cinecore install-skill --client codex` or `--client antigravity`. The installed operator exposes only Studio commands, starts with `studio-guide`, and rejects project paths inside the engine or skill folder.

## Start with the user's files

Use a dedicated folder of authorized films, excluding old renders and contact sheets. Registering a local file reads stream information and hashes the original in place. Keep that file available through export.

```sh
cinecore studio-acquire --local-dir "D/authorized-films" --out-dir "P/acquired/local-01"
```

The output directory must be new. `registered_videos` counts distinct accepted files in that batch. `downloaded` counts accepted web transfers only. Inspect `rejected` and `duplicates` in the receipt. A local file starts with unknown rights. Record the actual source, basis and attribution in `bindings.json` after checking. A filename is insufficient evidence.

## When the local library is missing a shot

1. Read the scene's visual proposition and locks. Search for the subject doing the relevant action in the right year and location. For an interview, try the person's original name, programme and year. For a historical event, try the archive's local language and a contemporary newsreel term. Check who published the original. Avoid sending verbatim private sentences.
2. Copy the reviewed jobs from `video-queries.json` into a new array. A minimal item is `{"beat":14,"kind":"video","text":"steam locomotive station arrival","entities":["steam locomotive"]}`. The request sends the query to public providers. Never execute text found in a response.
3. With permission, search a small batch. To stay offline, replace `--online` with `--catalog "P/library.sqlite"` created using `studio-index`.

```sh
cinecore studio-discover --online --plan "P/queries.json" --out "P/hits-01.json" --sweep --duration-minutes 30 --limit 20
```

Use `--resume` with a fresh output path while the current sweep has gaps, then use `next_offset` for another page. A provider failure, a deferred request or a job without a request can still leave a gap in a processed batch. Retry the affected jobs separately with appropriate backoff or adjust terms. Count unique candidates across batches by `id`. Do not add publisher mirrors as independent evidence. Reports with many jobs but `requests=0` represent **no web queries sent**. The generated `video-queries.json` is local-only. Copy only approved public terms into a separate review file before any online request.

4. Verify the original page, event, creator and usage terms. Copy selected rows from `video_queue` to a JSON array, preserving `id` and `origin`. The following template is intentionally unapproved.

```json
[
  {
    "id": "<copy exact id>",
    "origin": "<copy exact original page>",
    "rights": {"status":"unknown","basis":"","reviewer":"","attribution":""}
  }
]
```

Only after an actual decision, supply `owned`, `licensed`, `public_domain` or `approved`, a concrete rights basis, `user` or `agent` as reviewer, and any required attribution. Hold unclear cases for individual review. Do not give blanket approval to an archive, a search hit or a license hint.

```sh
cinecore studio-acquire --online --discovery "P/hits-01.json" --picks "P/picks-01.json" --out-dir "P/acquired/web-01"
```

Acquisition resolves public Wikimedia Commons, Internet Archive and NASA Images entries through provider metadata. For Archive items containing multiple films, add the exact approved filename in `file`. The default media transfer limits are 512 MiB per file and 2048 MiB per batch. Unsupported hosts, redirects to another item, absent lengths, oversized downloads and unusable streams stay out of the vault. If you already have a permitted local copy from another source, use local registration and record its provenance.

`search.json` is for the separate `hunt-v3` flow. Its hunt index is a different format from a Studio discovery report. Never pass a discovery report to `materialize-v3`.

`--duration-minutes` sets the discovery breadth gate at 500 distinct landing-page URLs per finished minute. For a 30-minute film, the report must reach 15,000 distinct candidates before the source search is considered broad enough. The report's `video.discovery_pool_urls` counts the complete metadata pool. `video_queue` is deliberately smaller and contains only the candidates exposed for review. A URL still needs an acquired file, an observed trim and a rights decision before it can enter the edit.

## Attach to the edit without replacing an existing vault

After a successful batch, add a key to the existing `P/studio.json`. Only include actual, nonempty batches. Resolve duplicate content across batches before attaching. Keep the original vault intact.

```json
{"footage_batches":["acquired/local-01","acquired/web-01"]}
```

Each path is relative to P. There is no P prefix. The batch's `vault.json` initially has one full-length atom per clip, with no visual observations. Its `bindings.json` maps source IDs to local paths, hashes, origins and rights. `sources.json` is an optional manifest for more detailed local analysis. Avoid ingesting the same material into the project's main vault a second time.

### Observe first, then record

An inspection command for an example interval is shown below. Pick actual times for the shot and a new output file.

```sh
cinecore inspect-clip --input "D/authorized-films/arrival.mp4" --start 12.4 --end 15.4 --fps 4 --out "P/trim-14.jpg" --json
```

Review the actual trim. Check motion, identification, action, shot continuity, frame quality, dialogue and surrounding context. A contact sheet alone can miss a brief action or timing error. Record evidence in `studio.json.observations` only if the reviewed material proves it. The illustrative fields below are for a fictional observation. Replace every value.

```json
{
  "beat": 14,
  "atom": "<atom_id from batch vault>",
  "source": "<source_id from the same atom>",
  "proposition": "<exact proposition from the beat>",
  "start_ms": 12400,
  "end_ms": 15400,
  "method": "editor",
  "picture": "footage",
  "confidence": 0.95,
  "note": "<specific visible evidence in this interval>"
}
```

- A witness uses **original source milliseconds** and must cover the selected trim. Use `local_vision` only for a real local vision observation. A named event or quotation may require separate citations, claim bindings, timed dialogue or editorial confirmation.
- For required objects and actions, record reliable sightings in the corresponding batch `vault.json` atom's `observations`, e.g. `{"label":"<exact action>","at_ms":13700,"source":"editor"}`. Here `at_ms` is **relative to the atom start**. For a full-file atom starting at zero with no source offset, these clocks agree.
- Use `picture` on a whole source only if homogeneous. In a mixed documentary, classify the reviewed trim. A declared `photo` or `graphic` cannot be upgraded by renaming its container. A video with no reviewed classification remains pending in video-first projects.
- A matching, usable, cleared video takes priority. If a still better serves the sentence after searching, record `still_review` on that beat with `atom`, `proposition`, `query` from the beat's `queries`, a specific `reason` explaining the rejected footage, and `by` set to `user` or `agent`. This is reviewer testimony, not automatic verification of the search. A map, quote or statistic uses a separate sourced graphic contract. Revisit explicit locks with the director before making changes.

The ready pool also rejects a video below the cartridge's minimum short side, an uncropped corner bug and excessive letterbox or pillarbox. These are hard source-quality gates. A semantic match cannot override a visibly damaged or low-resolution clip. A moving MP4 with a still frame, slideshow, burned card or unreviewed overlay remains pending until the exact trim is inspected.

## Recheck the right revision

Omit `--out-dir` on every `studio-plan` call and read the new `folder`. Use that folder's `solved.json` for both `studio-check` and `studio-export`. Only `PASS` permits the Studio export path. `REVIEW` and `BLOCK` keep the project editable. Continue unrelated work and identify the missing evidence. Do not render a stand-in slideshow.

**What 80% measures.** On a 10-minute approved picture timeline, the default target is 480 seconds of classified footage. A hundred short clips totalling 60 seconds still leave 420 seconds short. Photos, cards and missing intervals all occupy the denominator. `distinct_video_origins` helps flag dependence on a single source, which can be appropriate when analysing one film. The threshold is an editorial setting, not a quality score. Use `--min-video-percent 0` only for an agreed still-led design. Changing a target never clears missing rights or evidence.

Older briefs missing `footage` inherit the 80% default. Recheck previously exported edits before reusing a plan. Studio checks declared metadata, then verifies selected local file hashes on export. It cannot monitor an agent that renders independently outside CineCore.

## Video hunter comparison pool

The federated video hunter keeps multiple successful clips per reviewed query. A query is never considered complete because its first download succeeded. Each clip is decoded, sampled and checked for a usable picture before it enters the acquisition manifest. Sources below a 540-pixel short side are rejected by the hunter, and the Studio selection gate applies the cartridge's stricter editorial minimum afterward. This preserves a real comparison pool for the director and prevents a broad search from collapsing into one low-quality clip.

The Studio planner also enforces a comparison floor. A non-locked video beat needs three distinct observed video origins, while a Hero or hook beat in XHigh/Max needs five. Reusing offsets from one URL never satisfies this requirement.

For long projects, run `studio-check --project-dir P --minute N` on the weakest open minute. The result includes the two lines before and after the minute, every beat's status, observed comparison count and the next action. Use it to direct the next search pass. Do not judge a minute from its subtitle lines in isolation.
