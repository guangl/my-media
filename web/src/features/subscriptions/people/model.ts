import type { Details, PersonRule, Role, Show, VideoKind } from "../model";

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

export function withCredit(show: Show, details: Details | null): Show {
  const preferCard =
    !!show.releaseDate && (!details?.upcoming || !details.date || show.releaseDate >= details.date);
  const date = preferCard ? show.releaseDate : details?.date;
  return {
    ...show,
    credit: {
      ...details,
      date,
      upcoming: preferCard ? show.upcoming : details?.upcoming,
    },
    image: details?.poster,
    releaseDate: preferCard || details?.upcoming !== undefined ? date : undefined,
  };
}

export function isFC2(show: Show) {
  return show.kind === "av" && /^FC2-/i.test(show.ref?.replace(/^av:/, "") || show.title);
}

export function visibleCredit(show: Show, includeAll: boolean) {
  return includeAll || show.credit?.solo === true;
}
