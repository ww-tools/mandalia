import type { Action } from "../../api/types/Action.ts";
import type { Rule } from "../../api/types/Rule.ts";
import type { Trigger } from "../../api/types/Trigger.ts";
import { listed, PRIORITY, STATUS, TYPE } from "../../words/words.ts";

export const TRIGGER: Record<Trigger["on"], string> = {
  created: "a ticket is added",
  status_changed: "a ticket moves to",
  label_added: "a ticket gets the label",
  due_passed: "a due date passes",
};

export const ACTION: Record<Action["do"], string> = {
  set_priority: "set the priority to",
  add_label: "add the label",
  add_comment: "write the comment",
};

function when(t: Trigger): string {
  switch (t.on) {
    case "created":
    case "due_passed":
      return TRIGGER[t.on];
    case "status_changed":
      return `${TRIGGER[t.on]} ${STATUS[t.to]}`;
    case "label_added":
      return `${TRIGGER[t.on]} “${t.label}”`;
  }
}

function then(a: Action): string {
  switch (a.do) {
    case "set_priority":
      return `${ACTION[a.do]} ${PRIORITY[a.priority].toLowerCase()}`;
    case "add_label":
      return `${ACTION[a.do]} “${a.label}”`;
    case "add_comment":
      return `${ACTION[a.do]} “${a.body}”`;
  }
}

/** The whole rule as one sentence. */
export function ruleSentence(rule: Rule): string {
  const only = rule.only_types.length === 0 ? "" : `, only for the kind ${listed(rule.only_types.map((t) => TYPE[t].toLowerCase()))}`;
  return `When ${when(rule.trigger)}${only}, ${listed(rule.actions.map(then))}.`;
}
