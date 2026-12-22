# CineCore production modes

The mode controls review effort before a render. It changes research breadth, candidate depth and critique passes. Every mode uses the same evidence rules, video-first preference, word-clock timing and editorial scoring. A lower mode is never allowed to lower the quality floor or replace a missing shot with an unrelated one.

| Mode | Use it for | Planning target for 30 minutes | Candidates / beat | Research / critique | Practical expectation |
| --- | --- | ---: | ---: | ---: | --- |
| Max | Unresolved research or a one-off experiment where every hard beat has value-of-information evidence | 96M tokens, 160M soft ceiling | 32 / 10 alternatives | 6 / 6 passes | More search and review only. Never auto-publishes and always requires final agent/user review. |
| XHigh | A flagship film after local extraction and adaptive routing | 48M tokens, 80M soft ceiling | 18 / 6 alternatives | 4 / 4 passes | More search and review only. It keeps a final review gate. |
| High | A flagship film, difficult acting, contested facts or a new visual language | 24M tokens, 40M soft ceiling | 12 / 4 alternatives | 3 / 3 passes | More alternatives and review only. |
| Medium | A skilled individual’s normal release | 6M tokens, 10M soft ceiling | 6 / 2 alternatives | 2 / 2 passes | Best quality per remote token for most projects. |
| Low | Batch production and clear, low-ambiguity beats | 1.2M tokens, 2M soft ceiling | 3 / 0 alternatives | 1 / 1 pass | Same editorial core with less remote search and review. Hard beats still require grounding and are routed upward. |

The figures are planning budgets, not provider invoices. Local indexing, ASR, frame inspection and rendering are outside the figures. Adaptive routing can send only uncertain beats to XHigh or Max while leaving straightforward beats in Low or Medium. Max is a bounded policy, not an unlimited token request.

```text
cinecore studio-modes
cinecore studio-init --project-dir PROJECT --genre documentary --mode medium --intent "..."
```

## Demo

`CineCore-Modes-Comparison-60s.mp4` uses the first 20 seconds of the same **Lines of Power** cut three times. Each segment is labelled Low, Medium or High. The picture and editorial decision are intentionally identical. The file illustrates the visible cost ladder and the mode labels. It is not evidence that High automatically makes better art. Better art comes from better evidence, direction, candidate coverage and review.

The comparison is encoded at 720p for Low and 1080p for Medium and High so the file is easy to compare. Production mode itself does not force a lower output resolution.

The companion run report records the actual plan and check settings. In the
controlled demo, the approved picture is already fixed, so the selected beat
IDs remain the same across all three runs. That is intentional. It isolates
the editorial-effort setting from picture authorship. A project with multiple
grounded candidates exposes more alternatives to Medium and High for the
agent to review.

## Source breadth budget

Discovery has its own duration-based budget. CineCore targets 500 distinct candidate URLs per finished minute before agent selection. A 1-minute space film targets 500 candidates, and a 30-minute film targets 15,000. These are metadata candidates before local download, visual observation and rights review. They are not selected shots or proof of quality. Use studio-discover --duration-minutes 30 --sweep --online --limit 20 and keep the project in REVIEW/BLOCK while video.candidate_target_met is false.
