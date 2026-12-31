# Snapshot format

A snapshot is one file, `<id>.wgs`. It holds the tree of one scanned folder and
is never changed after it was written. This page describes version 1.

`src/snapshot/v1.rs` reads and writes it. `tests/fixtures/v1.wgs` is an example
that every later version must keep reading.

## Conventions

- **uN**: unsigned integer of N bits, little-endian.
- **varint**: unsigned integer of up to 64 bits in groups of seven bits, lowest
  group first. The highest bit of a byte says that another byte follows. At most
  ten bytes, and the tenth is at most 1.
- **zigzag**: a signed 64-bit integer `n` stored as the varint
  `(n << 1) ^ (n >> 63)`, so 0, -1, 1, -2 become 0, 1, 2, 3.
- **CRC-32**: the checksum of zip and gzip. `123456789` gives `CBF43926`.

## File

| offset     | size | content                                                    |
|------------|------|------------------------------------------------------------|
| 0          | 4    | `WGRW`                                                     |
| 4          | u16  | format version, 1                                          |
| 6          | u16  | packing: 0 plain, 1 raw deflate (RFC 1951, no zlib header) |
| 8          | u32  | header length `h`                                          |
| 12         | u64  | packed tree length `p`                                     |
| 20         | u64  | plain tree length `r`, equal to `p` if the packing is 0    |
| 28         | `h`  | header                                                     |
| 28 + h     | u32  | CRC-32 of everything before it                             |
| 32 + h     | `p`  | packed tree                                                |
| 32 + h + p | u32  | CRC-32 of the packed tree                                  |

The file ends there. Only the first six bytes are the same in all versions. A
reader that finds a higher version than it knows must stop after them.

`32 + h` is at most 65,536, so the first 64 KiB are enough to list a snapshot. A
scanned folder whose path does not fit cannot be stored.

## Header

| type          | content                                                       |
|---------------|---------------------------------------------------------------|
| varint, bytes | length and UTF-8 text of the absolute path of the root        |
| zigzag        | start of the scan, milliseconds since 1970-01-01 UTC          |
| varint        | duration of the scan in milliseconds                          |
| varint        | 1 if the space on the volume is known, otherwise 0            |
| varint        | size of the volume in bytes, 0 if unknown                     |
| varint        | free bytes on the volume, 0 if unknown                        |
| varint        | folders read                                                  |
| varint        | links that were not followed                                  |
| varint        | further names of files that were already counted              |
| varint        | cloud files without content on this disk                      |
| varint        | allocated bytes of the whole tree                             |
| varint        | logical bytes of the whole tree                               |
| varint        | files in the whole tree                                       |
| varint        | nodes with at least one flag                                  |

The last four repeat what the tree says. Sums stop at 2^64 - 1.

## Tree

The plain tree starts with ten varints: the number of nodes, and the length in
bytes of each of the nine columns. The columns follow in the same order, with
nothing between or after them. Each has one entry per node, except `name`.

| column   | type   | content                                                      |
|----------|--------|--------------------------------------------------------------|
| `up`     | varint | how many levels to go up from the previous node to the parent |
| `kind`   | u8     | bit 0: 0 folder, 1 file. Bits 1 to 3: flags                  |
| `shared` | varint | bytes the name has in common with the previous sibling       |
| `rest`   | varint | bytes of the name after that                                 |
| `name`   | bytes  | those remaining bytes of all names, one after the other      |
| `blocks` | varint | allocated bytes divided by 4096, at most 2^52 - 1            |
| `odd`    | varint | allocated bytes modulo 4096                                  |
| `slack`  | zigzag | allocated minus logical bytes, wrapping at 2^64              |
| `files`  | varint | number of files                                              |

**Order.** Node 0 is the root, a folder with an empty name and `up` 0. The others
follow in depth-first order. Siblings ascend strictly by the bytes of the name,
and a folder comes before a file of the same name. Only folders have children.

**`up`.** Keep the path from the root to the previous node, the node itself
included. Remove `up` nodes from its end. The last one left is the parent, and
the last one removed is the previous sibling. So 0 is a child of the previous
node and 1 a sibling of it. With `up` 0 there is no previous sibling, and
`shared` is 0.

**Names** are the bytes the system uses on Unix. Windows names are UTF-8, with
unpaired surrogates as three bytes each (WTF-8). `shared` is at most 127, even if
more bytes are equal.

**Sizes** of a folder only cover the files directly in it that have no node of
their own, which are those below 1 MiB of allocated bytes. Everything else is the
sum over the nodes below.

**Flags** say why content is missing: 1 no permission, 2 read only in part, 4
another file system that was not entered. Other bits are invalid.

## Limits for readers

A small file must not make a reader allocate without bounds:

- `r` is at most `32 * p + 1,048,576` for packing 1. A writer stores a tree that
  compresses better than that with packing 0.
- Every node takes at least nine bytes of the plain tree, so the number of nodes
  is at most `r / 9`.
- `shared` is at most 127, so names cannot grow from one to the next for free.

Everything that breaks a rule on this page makes the file damaged.

## The folder with the snapshots

The id is the start of the scan in seconds since 2025-01-01 UTC, with zeros in
front up to nine digits. If the id is taken, `-1`, `-2` and so on is added. Ids
only name files, the header holds the exact time and the root.

A snapshot is written to `<id>.wgs.part`, flushed and then renamed. The partial
file is created only if it does not exist, and it reserves the id. If one is
older than a day, whatgrew removes it before saving the next snapshot.

A snapshot contains the names of files and folders. On Unix, only the user can
read it, even in a folder that is open to others. On Windows, it has the access
rights of the folder it is in. The default folder is part of the user's profile
and closed to other normal users. **A folder set with `WHATGREW_DATA` or `--data`
outside the profile, such as `C:\snapshots` or one on another drive, can usually
be read and changed by every user of the PC.** whatgrew does not change these
rights. To keep such a folder private:

```
icacls C:\snapshots /inheritance:r /grant:r "%USERNAME%:(OI)(CI)F"
```
