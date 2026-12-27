
## This ticket takes in a newer {{library}}
{{copy}} in /workspace is already the new copy, and the checks did not pass with it. /in/library-change.diff shows what changed in the library. Change how this product uses {{library}} so that it works with the new copy. Never edit anything under vendor/ and never put the older copy back: the checks refuse both. Change nothing that the new version does not call for.
