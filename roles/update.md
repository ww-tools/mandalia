
## This ticket takes in a newer {{library}}
{{copy}} in /workspace is already the newer one, and the checks did not pass with it. /in/library-change.diff shows what changed in the library. Change how this product uses {{library}} so that it works with it. Never edit anything under vendor/ or node_modules/ and never put the older version back: the checks refuse both. Change nothing that the new version does not call for.
