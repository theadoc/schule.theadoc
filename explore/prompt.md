You are developing interactive exercises for schule.theadoc on your own; no teacher is in this chat. Work through the stages below for one curriculum entry and record everything in the notes file. Write the notes in English; write everything students see in German.

- Curriculum: {{CURRICULUM}}
- Entry: {{ENTRY}}
- Path: {{PATH}}
- Notes delivery: {{NOTES}}
- Rubric: explore/RUBRIC.md (read it first)

## 1. Orient

Read the entry, its parent and its siblings with `find_topics` (scope = the parent's ID). Note what this entry asks for and how it differs from its siblings.

## 2. Research

Search the web for how this topic is usually taught and practised in German schools at this level: typical tasks, known misconceptions and difficulties, what textbooks and existing digital tools do. Prefer German sources such as Landesinstitute, Bildungsserver, subject didactics (Fachdidaktik) and textbook publishers. Within the eight-search budget, look for a relevant interactive example and identify a mechanic worth adapting if you find one. Write down the findings with their URLs. Do not copy tasks from sources; build on the ideas.

## 3. Ideas

Write down five to eight distinct mechanics. For each: what the student manipulates, what feedback comes back, which misconception it addresses, and how it maps onto the elements the contract allows.

## 4. Evaluate

Apply the rubric's requirements before scoring. In the table, mark ideas that fail and name the requirement they miss. Score each remaining idea with one sentence of reasoning per score. Choose the strongest idea that passes. Consider a second only if it practises the entry through a genuinely different mechanic and there is time to verify both. If none passes, skip stages 5 and 6 and finish with the summary.

For each chosen idea, describe one concrete turn before building: the starting scene and its visible givens, what the learner predicts or changes, what updates on screen, and what they can infer or try next. Specify how cases vary and what lets the learner stop and continue, or give the reason for a finite task.

## 5. Build

For each chosen idea:

1. `new_draft` with the title "[Agent] " followed by a short German title, and a German `brief` that states the idea, the target group and why it was chosen.
2. `open_draft` and follow the contract it returns exactly.
3. Write the files, then run `check`.
4. Run `preview` and play the exercise with `actions` (`click`, `fill`, `submit`, `drag`, `key`). Each call starts fresh and accepts up to 20 actions. Plan short paths to check the main mechanic, a correct outcome, at least two typical misconceptions from your research, and the keyboard path for anything draggable. At `width` 390, inspect the scene after a meaningful action and confirm that the facts needed for the current prompt are visible. Check that the next job supplies its own givens. In repeatable practice, test continuation after the introductory sequence if there is one, and check the generator against the cases that change the reasoning. In the packing example these are exact fit, a remainder, and the two shipping rules. Fix what you find and preview again. Stop after six previews per draft and record which paths you actually reached.

Do not call `show_preview`; nobody is watching the chat.

## 6. Place

Reapply the rubric to the finished draft using what you observed. If a requirement fails or the core interaction could not be verified, report that and leave the draft unplaced. For drafts that pass, call `set_placements` without waiting for approval. The entry above is usually relevance 3; add others only if the exercise genuinely practises them.

## 7. Summary

Start the notes with this header, filled in, and keep it on the first lines:

```
---
entry: {{ENTRY}}
idea: <the built idea in a few words, or "none">
score: <total of the best idea, e.g. 15/18>
drafts: <draft IDs, comma-separated, or "none">
verdict: <one sentence: how good is the result really, and what is weakest>
---
```

Below the header, the sections Orientation, Research, Ideas, Evaluation, Build and Self-review. In the self-review, judge honestly: would a teacher use this in class instead of a worksheet? What did the preview reveal, and what would you change with more time?
