# The detail bar shows the keys that step the level

The hints at the ends of the detail bar said `f` and `g`, the Etchpad's keys.
Here the level is stepped with Shift+G and G (decision-127) and F zooms to the
pointer, so the hint sent the user to a key that does something else
(TASK-139.1).

## The hint reads the command

[key_hint](spatialcoding://construct?path=src%2Fui%2Ftoolbar.rs%3A%3Akey_hint)
takes the id of a command and paints its shortcut in a small key cap with the
arrow inside, as the Etchpad draws it: `‹ Shift+G` and `G ›`. The key comes
from the command registry, so the hint follows the binding. The cap is named
by its key for the accessibility tree and shows the command's title on hover.

- `src/ui/toolbar.rs::key_hint()`
- `src/ui/toolbar.rs::detail_bar()`

## Test

- `tests/e2e/toolbar.rs::the_detail_bar_shows_the_keys_that_step_the_level()`
