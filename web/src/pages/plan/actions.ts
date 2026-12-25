import type { PlanDetail } from "../../api/shapes.ts";
import type { Product } from "../../api/types/Product.ts";
import { put, send } from "../../data/cache.ts";
import { go } from "../../data/url.ts";

export async function answerItem(plan: number, item: number, answer: string): Promise<void> {
  await send("POST", `/plans/${plan}/answers`, { item, answer }, ["plan"]);
  put<PlanDetail>(`/plans/${plan}`, (d) => ({ ...d, items: d.items.map((i) => (i.id === item ? { ...i, answer } : i)) }));
}

export function askForChange(plan: number, note: string): Promise<unknown> {
  return send("POST", `/plans/${plan}/changes`, { note }, ["plan"]);
}

export function approvePlan(plan: number): Promise<Product> {
  return send<Product>("POST", `/plans/${plan}/approve`, undefined, ["plan", "tickets"]);
}

export function retryPlan(plan: number): Promise<unknown> {
  return send("POST", `/plans/${plan}/retry`, undefined, ["plan"]);
}

export async function cancelPlan(plan: number): Promise<void> {
  await send("POST", `/plans/${plan}/cancel`, undefined, ["plan"]);
  go("/");
}
