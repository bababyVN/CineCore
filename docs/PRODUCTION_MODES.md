# CineCore production modes

The mode controls editorial effort before a render. It changes research breadth, candidate depth and critique passes. It does not remove the evidence, rights, voice-clock or release gates.

| Mode | Use it for | Planning target for 30 minutes | Candidates / beat | Research / critique | Practical expectation |
| --- | --- | ---: | ---: | ---: | --- |
| High | A flagship film, difficult acting, contested facts or a new visual language | 24M tokens, 40M soft ceiling | 12 / 4 alternatives | 3 / 3 passes | Maximum options and the most careful agent review. Slowest and most expensive. |
| Medium | A skilled individual’s normal release | 6M tokens, 10M soft ceiling | 6 / 2 alternatives | 2 / 2 passes | Best quality per remote token for most projects. |
| Low | Batch production and clear, low-ambiguity beats | 1.2M tokens, 2M soft ceiling | 3 / 0 alternatives | 1 / 1 pass | Fast and economical. Hard beats still require grounding. Difficult beats are routed upward. |

The figures are planning budgets, not provider invoices. Local indexing, ASR, frame inspection and rendering are outside the figures. A routing pass can send only the uncertain beats to High while leaving straightforward beats in Low or Medium.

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
