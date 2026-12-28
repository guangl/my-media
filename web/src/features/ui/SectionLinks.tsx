import type { LucideIcon } from "lucide-react";
import { useEffect, useRef, useState } from "react";

type SectionLink = { id: string; title: string; icon: LucideIcon };

export function SectionLinks({ items, label }: { items: SectionLink[]; label: string }) {
  const [current, setCurrent] = useState(items[0]?.id);
  const rail = useRef<HTMLElement>(null);

  useEffect(() => {
    const sections = items.flatMap(({ id }) => document.getElementById(id) ?? []).reverse();
    function update() {
      const top = (rail.current?.getBoundingClientRect().top ?? 0) + 80;
      const active = sections.find((section) => section.getBoundingClientRect().top <= top);
      const bottom =
        window.innerHeight + window.scrollY >= document.documentElement.scrollHeight - 1;
      // A short final section may never reach the top of the viewport.
      const target =
        bottom &&
        sections.find((section) => {
          const rect = section.getBoundingClientRect();
          return section.matches(":target") && rect.top >= 0 && rect.top < window.innerHeight;
        });
      setCurrent(
        (target || (bottom && window.scrollY > 0 ? sections[0] : active))?.id ?? items[0]?.id,
      );
    }
    const observer = new ResizeObserver(update);
    sections.forEach((section) => observer.observe(section));
    window.addEventListener("scroll", update);
    window.addEventListener("hashchange", update);
    return () => {
      observer.disconnect();
      window.removeEventListener("scroll", update);
      window.removeEventListener("hashchange", update);
    };
  }, [items]);

  useEffect(() => {
    const list = rail.current;
    const link = list?.querySelector<HTMLElement>("[aria-current]");
    if (link && list && list.scrollWidth > list.clientWidth) {
      list.scrollLeft = link.offsetLeft - (list.clientWidth - link.offsetWidth) / 2;
    }
  }, [current]);

  return (
    <aside className="prefLinks" ref={rail} aria-label={label}>
      {items.map(({ id, title, icon: Icon }) => (
        <a key={id} href={"#" + id} aria-current={current === id ? "location" : undefined}>
          <Icon size={18} aria-hidden />
          {title}
        </a>
      ))}
    </aside>
  );
}
