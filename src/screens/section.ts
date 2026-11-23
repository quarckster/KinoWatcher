// Catalogue section: tab chips + paged poster grid (Android RootActivity).

import { posterCard } from "../ui/components";
import type { Screen } from "../ui/router";
import { t } from "../i18n";
import { openItem } from "./item";
import { gridScreen } from "./grid";
import { SECTIONS, type Section, type TabId } from "./sections";

/** `tab`: the tab to open on (default: the first). */
export function sectionScreen(id: string, tab?: TabId): Screen {
  const section = SECTIONS.filter((s) => s.id === id)[0] as Section;
  return gridScreen<any>({
    title: section.title,
    tabs: section.tabs,
    initialTab: Math.max(0, tab ? section.tabs.map((x) => x.id).indexOf(tab) : 0),
    columns: 6,
    card: (it) => posterCard(it, () => openItem(it.id), "grid-card"),
    emptyText: t("section_empty"),
  });
}
