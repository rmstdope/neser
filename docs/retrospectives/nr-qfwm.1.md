# nr-qfwm.1: the agreed experience quoted words the page never shows

**What happened.** The acceptance says that opening the Game Boy debugger makes the status bar read "Debugger paused", "just as it does for an NES game". The NES panel does call `setStatus("Debugger paused")`. But on the web, `setStatus` drops every message that is not an error: it clears the status line and returns. So the words have never appeared for the NES either. The mockups drew a status bar that the page does not have.

**Why.** The UX stage described the NES behaviour from the code's call site, `setStatus("Debugger paused")`, without checking what `setStatus` does with a non-error message.

**Cost.** I found this while writing the Playwright spec, which could not assert the words. Matching the NES panel was the agreed intent, so I set the words the way the NES panel does, recorded that in the plan's *Decided by me*, and flagged it to the navigator in the PR. Making the words visible would change both consoles' panels, which is a UX decision. No rework was needed.

**Prevent by.** In `agree-experience`, when an acceptance line says "as it does today" and quotes on-screen words, check that the running page shows those words (the browser, or an existing integration spec that asserts them) before quoting them as agreed.

**Seen before.** No. `web-steel-glow-1.md` is about the status line's styling, not about messages being dropped.
