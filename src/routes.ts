// The router's recent decisions, kept for the Models page.
import type { Decision, Effort, Level } from "./api";

export interface RouteLog {
  ts: number;
  level: Level;
  effort: Effort;
  alias: string;
  free: boolean;
  prompt: string;
}

export function logRoute(d: Decision, prompt: string) {
  const list = routes();
  list.push({ ts: Date.now(), level: d.level, effort: d.effort, alias: d.alias, free: d.free, prompt: prompt.slice(0, 120) });
  localStorage.setItem("routee.routes", JSON.stringify(list.slice(-300)));
}

export function routes(): RouteLog[] {
  return JSON.parse(localStorage.getItem("routee.routes") ?? "[]");
}
