# Director Rules — Phê Phim Narrative Recap
1. **Lock Story Beats to Film Scenes:** Read `story_bible.json` first and bind every narrative beat via `required_scene_id` or `preferred_scene_ids` so characters and locations match the plot chronology strictly.
2. **Cinema Shot Grammar:** Let the solver progress naturally `WS -> MS -> CU` inside locked scenes without jumping backward in time.
3. **Quote Breaks:** Insert `tier: "quote"` at dramatic turning points where original film dialogue carries emotional weight (`quote_volume = 0.95`).
4. **2fps Action Slicing:** Use `cinecore dense-slice` inside fast action/fighting/kidnapping scenes instead of using wide blurry trailer cuts.
