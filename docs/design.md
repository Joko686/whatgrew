# Design

## Pipeline

`scan` builds a `Tree` -> `snapshot` stores it -> `diff` compares two trees ->
`report` or `tui` shows the result. `app` ties them together for each command.
The types in `src/model.rs` and `src/diff/mod.rs` are the contract between the
parts.

## Rules

1. **Read only.** The scanned tree is never written to, and reading it never
   downloads a cloud file.
2. **Rows add up.** For every report,
   `net == sum(changes) + sum(uncertain) + elsewhere`, and no byte is part of
   two rows.
3. **Say what is missing.** A folder that could not be read is flagged in the
   tree, stored in the snapshot, counted in every report. A folder that was
   readable in only one of two scans never shows up as growth.
4. **Same tree, same numbers.** Two scans of an unchanged folder give identical
   trees, whatever the number of threads. A file with several hard links counts
   once, at the path that sorts first.
5. **No panics** on any file name, tree shape or snapshot content. Trees can be
   deeper than the call stack, so nothing recurses along them.
6. **Guesses are marked** as `likely`.

## Tree

Sizes are allocated bytes: what the files occupy on the disk. Files of at least
1 MiB have their own node, smaller ones are summed up in their folder. This
keeps snapshots small and still names the single file that matters. The space
that folders themselves occupy is not counted.

## Attribution

`attribute` starts with one amount per entry: the change of the files that
belong to the entry itself. Every step only moves amounts from one entry to
another, or from the real changes to the uncertain ones. That is why the sums
hold whatever the steps conclude. The steps, in this order:

1. **Visibility.** If only one scan could enter a folder (`DENIED`,
   `OTHER_FS`), the whole difference below it is uncertain. If only one scan
   read a folder in part (`INCOMPLETE`), what this scan did find is certain:
   entries only it has, entries both have, and small files that take more space
   than in the complete scan. Uncertain is what it lacks: entries only the
   complete scan has, and small files that take less space. A flag on both sides
   changes nothing, most likely the same entries are missing twice.
2. **Moves.** A vanished and an appeared entry are the same if everything in
   them is equal: kinds, sizes, file counts, flags and the names below them. They
   must be at least 1 MiB, and no other vanished or appeared entry may look the
   same. Moves are looked for before the parts missing from an incomplete folder
   are declared uncertain, because finding the content elsewhere explains more
   than "maybe not listed".
3. **Events.** Everything in a new or removed folder belongs to its topmost new
   or removed folder.
4. **Replaced siblings.** Names are equal as a series if they are equal after
   replacing each number, UUID and hexadecimal word of eight or more characters.
   Vanished and appeared siblings of one series and kind are paired, highest
   number first. Only the net change of a pair counts, as a change of the folder
   they are in. What finds no partner stays an addition or removal.
5. **Files that crossed 1 MiB.** A file gets a node when it reaches 1 MiB and
   leaves the sum of small files in its folder. It is reported as grown, not as
   new, if exactly as many small files are missing from the folder as large ones
   appeared, none of the large ones vanished, and the missing ones took less than
   1 MiB each on average. For one file, its former size is known and taken from
   the folder. For several, only the sum is known: it stays with the folder, and
   the former size of each reads as zero. The reverse holds for files that
   shrank. Deleting one small file and creating one large one in the same folder
   looks exactly like this, and is reported as grown.
6. **Rows.** See below.

### Which entries get a row

Seen from the leaves up, an entry gets a row once the change that no row below
it explains reaches a threshold. Anything smaller is handed to the parent, so
many small changes surface in the closest folder that holds enough of them. The
root never gets a row, what reaches it is `elsewhere`.

The threshold starts at `min`. If that gives more than `top` rows, it is raised
just until the list fits. Smaller culprits then fold into their folder instead
of being cut off. A list that is too long also loses rows that are lost in the
crowd: if a folder has a row of its own, and `top` rows like the smallest one
inside could not explain as much as that row does, the small one folds into it.
So a cache with hundreds of similar files is one row and does not push out
others. Uncertain amounts go through the same steps in a list of their own with
the same limits. There the root may have a row, so that `elsewhere` only holds
uncertain bytes if they are below `min` in total.

`Rest` means that `delta` is not the whole difference between `before` and
`after`, or that another row is about something inside.

### What moves and replacements look like

A move inside the scanned folder changes nothing. Its row is at the new place,
says `Appeared` and `moved_from`, has a `delta` of zero, and `before` equals
`after`: the size of what was moved. There is no row for the old place, and the
folders on both ends count without the moved bytes. Rows are sorted by effect,
so moves come last, and they only use lines that real changes left free. Showing
`+20 GiB` at the new place and `-20 GiB` at the old one would add up as well, but
it would put something that filled no disk at the top of the answer.

If siblings were replaced directly in the scanned folder, there is no row for
their folder. Then the entry that explains the direction speaks for the pair: the
new one if the net change is positive, the old one if it is negative. `before` is
the size of the old and `after` the size of the new entry.

### Limits

Sizes are cut off where the total would exceed 8 EiB, so no sum of differences
can overflow. Only a made-up snapshot can contain that much.

## Likely causes

`cause::guess` names the program behind a row from its full path: the scan root
and the path below it. It reads nothing from the machine it runs on, since a
snapshot may come from another system.

The rules are tables in `src/cause/`. A pattern is a run of whole path
components, compared ignoring ASCII case, with `*` for one component and
`*.ext` or `name*` for the end or start of one. A leading `/` ties it to the top
of a Unix file system and `*:` to a Windows drive, so `tmp` or `WinSxS` in any
other place proves nothing. An entry below a match gets the same guess. If
several rules match, the one that ends deepest wins, then the longest. A match
that ends within the scan root is dropped: it would be the same for every row.

A wrong guess is worse than none. Broad folders such as `AppData/Local` and
plain names such as `cache`, `build` or `target` get no guess, and only what
Cargo puts in `target` counts. If the path of a row says nothing, but a single
entry inside explains at least nine tenths of the change, the path of that entry
is looked at. So a new `target` folder is recognised by its `debug` folder. A
program told to store its data elsewhere is not found.

A hint names the command or setting that cleans the place up, says if that
loses something, and never suggests deleting files by hand.

## Interactive view

`state` holds what is selected and what a key does, `screen` turns it into the
same kind of lines that the text report consists of, `loader` reads and compares
snapshots on its own thread. Only `tui/mod.rs` touches the terminal.

- The rows of the answer come from `report`, so both always say the same.
- The timeline starts at zero unless all sizes are within a factor of two. Then
  it starts at the lowest one and says so.
- Columns stand at their real time. Snapshots too close for that share a column,
  in which the selected ones win over the newest.
- Old numbers never show below new marks: a new selection clears the answer.
- Browsing shows plain differences between the two trees, which add up in every
  folder. A move therefore counts at both places there. It has no colour and says
  where the content went.
