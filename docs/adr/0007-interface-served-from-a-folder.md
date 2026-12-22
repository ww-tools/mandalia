# 0007. The interface is served from a folder, not compiled in

## Context

The kernel serves the web interface to the app's window. The interface is built by its own
tool chain. Compiling its files into the program would make every build and test of the Rust
side wait for the interface to be built first, and a missing or stale bundle would break
them. A29 asks that the image id covers what a release runs.

## Decision

The bundle is not compiled into the program. The kernel is told a folder at start and serves
the interface's files from it: `index.html` for a path that names no file, nothing outside
the folder, no folder listing. In a release the kernel image holds the folder at a fixed
path, so the image id still covers it and A29 is unaffected.

## Consequence

The Rust side builds and tests without the interface; its tests use a folder with two small
files. The image build must copy the built interface to that fixed path and start the kernel
with it, and a kernel started with a wrong folder answers "nothing at that address" instead
of failing to build. The program alone, outside its image, has no interface.
