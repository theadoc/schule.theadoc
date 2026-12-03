# Rubric for exercise ideas

Apply the requirements below before scoring. Score each remaining idea from 0 to 3 per criterion. Build only ideas with at least 13 of 18 and no criterion at 0. Apply the same requirements again to the finished draft before placement.

## Required

- **A meaningful consequence.** Name an action the learner takes, what changes on screen in response, and what the change helps them understand. The core activity must use this relationship. A sequence of number fields with explanations after submission fails, even if a final screen includes an interactive element.
- **Visible givens.** At every prompt, the learner can find all the facts the task assumes in the active view, including any result carried forward from an earlier step. Related steps may share a scene. A separate exercise or job must open with its own starting facts. Values the learner is being asked to find can remain unknown.
- **A scene that explains the situation.** When objects, groups, or locations matter to the reasoning, depict them with a simple illustration that reflects the current state. Use colored SVG strokes, countable objects or labeled bundles, and labels for distinctions that matter. A decorative picture alongside a form fails this requirement.
- **Continuation for repeatable practice.** Offer another suitable case on demand and a clear point to stop. Generate or assemble cases from valid parameters, with deliberate variation in what learners have to notice. A task with an intrinsic ending or a teacher-requested limit may be finite. Record the reason when proposing a finite exercise.

## Criteria

1. **Agency.** The student constructs, adjusts, predicts or decides, and the result depends on what they did. 0: they pick one of a few given answers. 3: every step is their own move, such as setting a value, building a term or predicting before checking.
2. **Diagnostic feedback.** The feedback answers the specific mistake: it names the misconception, shows the consequence of the wrong move or gives a counterexample. 0: only "right" or "wrong". 3: typical wrong answers each get their own response that helps the next attempt.
3. **Learning per minute.** Many meaningful decisions, little reading and waiting. Cases vary the reasoning, for example by changing a constraint while holding other quantities fixed. 0: one long text with a few questions. 3: the learner can make, inspect and revise decisions in quick succession throughout a short practice session.
4. **Curriculum fit.** It practises exactly what the entry asks, at the level of that school year, and not merely knowledge the entry assumes.
5. **Classroom fit.** It works without setup by the teacher, without an account and on a phone, in five to fifteen minutes. The German is plain and suits the age group.
6. **Buildable within the contract.** See `web/contract.md`: HTML, SVG and canvas with full DOM access, pointer and keyboard events, CSS animation, images from `assets/`, and the libraries three.js, d3 and KaTeX. 0: the idea needs network access, other websites, sound, video, the camera or the microphone. 3: it is clearly buildable in one exercise of a few hundred lines.

## Disqualified

- Flashcards, or a multiple-choice quiz under another name.
- A text to read with questions afterwards.
- Points, badges or timers over an otherwise passive task.
- Anything that needs audio, video, the camera, the microphone or the network.
- Dragging or drawing that has no keyboard alternative.
- Content that is only correct for one federal state or textbook without saying so.
