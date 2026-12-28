<script lang="ts">
  // The team of the open book: its people and what this person can do in it. A book without one can be shared here.
  import Check from "@lucide/svelte/icons/check";
  import Copy from "@lucide/svelte/icons/copy";
  import { app, guard, inWords, w } from "../app.svelte.ts";
  import Dialog from "../Dialog.svelte";
  import { pagesIn, rangesOf } from "../ranges.ts";
  import { r } from "../review/state.svelte.ts";
  import Share from "./Share.svelte";
  import { accept, along, asking, assign, copy, giveBack, giveFiles, isOut, leads, leaveTeam, me, newInvitation, pageOf, people, removeMember, setReviews, t, takeAlong, takeBackAll, view, type Member } from "./team.svelte.ts";

  const now = $derived(view());
  const total = $derived(r.book?.pages.length ?? 0);
  const ids = $derived(r.book?.pages.map((p) => p.id) ?? []);
  const taken = $derived(along());
  /** What is asked once more before it is done. */
  let sure = $state<{ text: string; yes: string; run: () => unknown } | null>(null);
  let range = $state("");
  let mine = $state<Record<number, string>>({});
  const status = $derived(!now || isOut() ? w("teamCopy") : now.standing === "waiting" ? w("teamWaiting") : now.standing === "offline" ? w("teamOffline") : now.complete ? w(`teamHow_${t.team!.how}`) : w("teamFetching"));

  const chosen = (text: string) => {
    const pages = pagesIn(text, ids);
    if (!pages) app.problem = w("pagesWrong");
    return pages;
  };
  const give = guard((member: Member) => {
    const pages = chosen(mine[member.id] ?? "");
    if (pages) return assign(member.id, pages);
  });
  const take = guard(async () => {
    const pages = range.trim() ? chosen(range) : null;
    if (!pages?.length) return;
    await takeAlong(pages);
    range = "";
  });
  const doing = ({ id, online, pages }: Member) => {
    const at = pageOf(id);
    return [at >= 0 ? w("teamOnPage", at + 1) : online ? w("teamHere") : w("teamAway"), pages.length ? w("teamPages", rangesOf(pages, ids)) : ""].filter(Boolean).join(w("comma"));
  };
</script>

<Dialog title={w(t.team ? "team" : "shareTitle")} close={() => (t.panel = null)} wide>
  {#if app.problem}<p class="bad" role="alert">{app.problem}</p>{/if}
  {#if sure}
    <p>{sure.text}</p>
    <footer>
      <button data-first onclick={() => (sure = null)}>{w("cancel")}</button>
      <button class="bad" onclick={() => { const { run } = sure!; sure = null; run(); }}>{sure.yes}</button>
    </footer>
  {:else if !t.team}
    <Share />
  {:else}
    <p class="soft" role="status">{status}{now?.unsent ? ` ${w("teamUnsent", now.unsent)}` : ""}</p>
    {#if now?.trouble && now.standing !== "in"}<p class="bad">{inWords(now.trouble)}</p>{/if}

    {#if leads() && t.team.invitation}
      <section class="invite">
        {#if t.team.code}
          <div><span class="soft">{w("teamCode")}</span><strong class="code" dir="ltr">{t.team.code}</strong></div>
        {/if}
        <div>
          <span class="soft">{w("teamInvitation")}</span>
          <div class="key"><input readonly dir="ltr" aria-label={w("teamInvitation")} value={t.team.invitation} onfocus={(e) => e.currentTarget.select()}><button onclick={() => copy(t.team!.invitation!)}><Copy />{w("copyIt")}</button></div>
        </div>
        {#if t.team.how === "near" && people().length < 2}<p class="soft">{w("shareNearHow")}</p>{/if}
        <button class="link" onclick={() => (sure = { text: w("newInvitationSure"), yes: w("newInvitation"), run: newInvitation })}>{w("newInvitation")}</button>
      </section>
    {/if}

    {#each asking() as one (one.id)}
      <div class="strip"><span><bdi>{one.name}</bdi> {w("teamAsks")}</span>
        <button class="main" onclick={() => accept(one.id)}><Check />{w("letIn")}</button>
        <button onclick={() => removeMember(one.id)}>{w("notIn")}</button></div>
    {/each}

    {#if people().length}
      <h3>{w("teamPeople")}</h3>
      <ul class="people">
        {#each people() as one (one.id)}
          <li>
            <i class={["dot", { done: false, on: one.online }]}></i>
            <span><strong><bdi>{one.name}</bdi></strong> <span class="soft">{one.id === now?.you ? w("teamYou") : ""} {one.role === "leader" ? w("teamLeader") : ""}</span>
              <span class="soft doing">{doing(one)}</span></span>
            {#if leads() && one.id !== now?.you}
              <details>
                <summary>{w("more")}</summary>
                <form class="key" onsubmit={(e) => { e.preventDefault(); give(one); }}>
                  <input placeholder={w("pagesHint")} aria-label={w("teamOnly")} title={w("teamOnly")} value={mine[one.id] ?? rangesOf(one.pages, ids)} oninput={(e) => (mine[one.id] = e.currentTarget.value)}>
                  <button>{w("teamAssign")}</button>
                </form>
                <div class="bar">
                  <button onclick={() => (sure = { text: w("takeBackSure", one.name), yes: w("takeBackAll"), run: () => takeBackAll(one.id) })}>{w("takeBackAll")}</button>
                  <button class="bad" onclick={() => (sure = { text: w("removeSure", one.name), yes: w("removeMember"), run: () => removeMember(one.id) })}>{w("removeMember")}</button>
                </div>
              </details>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}

    {#if leads()}
      <div class="row"><div><strong>{w("teamReviews")}</strong><span class="soft">{w("teamReviewsMore")}</span></div>
        <div class="tabs" role="group" aria-label={w("teamReviews")}>
          {#each [[1, "one"], [2, "two"]] as const as [n, name]}<button aria-pressed={now!.about.reviews === n} onclick={() => setReviews(n)}>{w(name)}</button>{/each}
        </div></div>
    {/if}

    {#if me() && now?.standing === "in"}
      <div class="row"><div><strong>{w("along")}</strong><span class="soft">{taken.length ? w("alongNow", rangesOf(taken, ids)) : w("alongMore")}</span></div>
        <form class="key" onsubmit={(e) => { e.preventDefault(); take(); }}>
          <input class="short" placeholder={total > 1 ? `1-${Math.min(20, total)}` : "1"} aria-label={w("along")} bind:value={range}>
          <button disabled={!range.trim()}>{w("alongTake")}</button>
          {#if taken.length}<button type="button" onclick={giveBack}>{w("alongBack")}</button>{/if}
        </form></div>
    {/if}

    {#each t.team.needed as { name, pages }}
      <div class="row"><div><strong><bdi>{name}</bdi></strong><span class="soft">{w("fileNeeded", pages)}</span></div><button onclick={giveFiles}>{w("chooseFiles")}</button></div>
    {/each}

    <p class="soft">{w("teamShares")}</p>
    <footer>
      <button class="bad" onclick={() => (sure = leads() ? { text: w("teamEndSure"), yes: w("teamEnd"), run: leaveTeam } : { text: w("teamLeaveSure"), yes: w("teamLeave"), run: leaveTeam })}>{w(leads() ? "teamEnd" : now && !isOut() ? "teamLeave" : "teamMakeOwn")}</button>
    </footer>
  {/if}
</Dialog>
