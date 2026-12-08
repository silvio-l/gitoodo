<!-- after: group-accounts -->

**Add account** opens the token wizard; **Replace token …** on an account (the key icon, or the button while the token has a problem) opens a small dialog instead: paste the new token, **Save**, done. Gitoodo checks that it belongs to the same user and has the permissions the sync needs, keeps the old token until then, and asks before it saves a token that only lacks permissions for answering or working. The background services use it from their next cycle. The wizard first asks **What should Gitoodo do with your repositories?** with **Answer questions**, **Work directly** or **Orchestrator**, preselected from your operating mode. Then it lists, in one block, every permission the token needs for that choice: one row per permission with what it is for, **Everything else** (leave it unticked) and **Your account’s role in the repository**, which is granted in the repository’s collaborator settings, not on the token. On GitHub it covers classic and fine-grained tokens. The wizard continues only after you tick **I have set these permissions on the token**; permissions the forge reports missing are marked **missing**.

<!-- after: leftovers -->

**Leftovers** lists finished workers that left unsaved work behind, each with **Push as backup branch and remove** or **Discard**. It appears only while there are any; before 2026-11 it sat on the **Control** page of **All repos**.

<!-- after: group-general -->

**Storage** shows what fills the disk and what Gitoodo cleans up by itself. When space runs low, Gitoodo first removes the build output of ended and waiting runs, caches and old temporary files; while that is enough, the page shows a calm line and new workers wait a moment. The status bar warns and a notification comes only when you can or must act: the clean-up did all it may without you, or it failed. It turns critical only when running workers are paused. Freed amounts count the last 24 hours; Gitoodo removes the build output of your own repositories only after you confirm.
