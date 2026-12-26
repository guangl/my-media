import type { PersonRule, Role, VideoKind } from "../model";

export const roleLabels: Record<Role, string> = {
  director: "导演",
  actor: "演员",
  actress: "女优",
};
export const roles: Record<VideoKind, Role[]> = {
  movie: ["director", "actor"],
  series: ["actor"],
  av: ["actress"],
};

export function visiblePeople(people: PersonRule[] | undefined, kinds: string[]) {
  return (
    people?.filter(({ kind, role }) => kinds.includes(kind) && roles[kind]?.includes(role)) ?? []
  );
}

export function matchingRule(people: PersonRule[], kind: VideoKind, role: Role, ref: string) {
  return people.find((p) => p.kind === kind && p.role === role && p.ref === ref);
}
