
## This ticket is from a performance hunt: measure it again
- Put main, as it was before this ticket, beside /workspace: `mkdir /tmp/main && git -C /workspace archive {{base}} | tar -x -C /tmp/main`, then install and build there (copy /workspace's installed packages when the lock file is the same).
- Measure both with the ticket's way of measuring, in turns (before, after, before, after), also under the bad conditions the ticket names, and compare. The builder says:
{{measured}}
- Blocking: the win is not there when measured again, a bad condition got worse, a result changed, or the risk is still high (say what makes it high). Give your numbers as the proof.
