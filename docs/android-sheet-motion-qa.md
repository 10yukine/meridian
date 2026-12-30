# Android portrait sheet motion verification

| Surface | Motion | Physical QA to run |
| --- | --- | --- |
| Home release announcement; Your Updates (title menu, row menu, release details) | Shared slide and dim, in/out | Dismiss with outside tap, Back, and swipe where offered. Open Home → Your Updates without showing an outgoing sheet on the new page. |
| Profile options and share notice; Name & details; Mod actions and Remove confirmation; installed Sort | Shared slide and dim, in/out | Back/outside as appropriate; reopen, verify short grip swipe, cancel/continue flow; start and dismiss IME before closing Name; verify no accidental action under a moving panel. |
| First preparation: Installed mods / More / Cancel preparation | Shared slide and dim, in/out, without clearing the setup owner | Back from cancel to More, then Back to the player. Keep app-owned download controls and scrolling scoped to the correct owner. |
| Create profile choice sheet; Skins Wardrobe / Capes | Shared slide and dim, in/out; existing grip settle retained | Button, Back, outside and grip as applicable, then verify model/controls still align and dragging does not double-animate. |
| Android Runtime Health, Language, Mod Details, Game Logs; account drawer and profile picker | Existing animated paths unchanged | Verify at least one open/close in both animation settings. |

Launcher **Animations Off** makes every new path synchronous; the launcher preference remains the source for reduced motion. Full-screen routes (Add to profile, Find, Cover, installed import manager, profile naming after Create), Android's keyboard and system pickers are not in-app bottom sheets. Compact floating and desktop alternatives retain their existing presentation.

Standalone state tests and parser checks do not prove physical frame presentation. Test these on the isolated Android QA package before making a release claim.
