//! Importing from another supplement: pick the file (it must validate against the same
//! schema), pick a chapter and what to keep of it, or one paragraph, then say what to do
//! about each thing it names that this supplement doesn't have.

use std::collections::HashSet;

use leptos::prelude::*;
use leptos::task::spawn_local;
use shared::block::Container;
use shared::import::{self, ImportEdit, Item, Key, Need, Origin, Report};
use shared::statblock::fresh;
use shared::{Change, OpenedDoc};

use crate::api;
use crate::apply::apply;
use crate::state::ctx;

/// "monster" -> "Monster entry": what a needed thing is called in the list.
fn kind_name(kind: &str) -> &'static str {
    match kind {
        "monster" => "Monster",
        "noun" => "Person, place or thing",
        "spell" => "Spell",
        "item" => "Item",
        "data" => "Data value",
        "image" => "Image",
        "chapter" => "Chapter",
        "figure" => "Figure",
        "table" => "Table",
        "sidebar" => "Sidebar",
        "parcel" => "Treasure parcel",
        _ => "Element",
    }
}

/// `place`: where a paragraph goes (after which child); None imports a chapter.
#[component]
pub fn ImportDialog(tab_id: u32, place: Option<(Container, Option<usize>)>) -> impl IntoView {
    let app = ctx();
    let Some(tab) = app.tabs.with_untracked(|t| t.iter().find(|t| t.id == tab_id).copied()) else {
        app.dialog.set(None);
        return ().into_any();
    };
    let is_chapter = place.is_none();
    let place = StoredValue::new(place);
    let from = RwSignal::new(None::<OpenedDoc>);
    let problem = RwSignal::new(None::<(String, Vec<String>)>);
    let checking = RwSignal::new(false);
    // The chapter's name, and the paths of the parts of it left out.
    let chapter = RwSignal::new(String::new());
    let new_name = RwSignal::new(String::new());
    let off = RwSignal::new(HashSet::<Vec<usize>>::new());
    // Or the paragraph's path.
    let para = RwSignal::new(None::<Vec<usize>>);
    // What gets a placeholder instead of coming along.
    let held = RwSignal::new(HashSet::<Key>::new());
    // The second page: what's missing here.
    let asking = RwSignal::new(false);
    let close = move || app.dialog.set(None);

    let chapters = Memo::new(move |_| from.with(|f| f.as_ref().map(|d| import::outline(&d.source)).unwrap_or_default()));
    let taken = move || import::outline(&tab.doc().source).into_iter().map(|c| c.key).collect::<Vec<_>>();
    let choose_chapter = move |name: String| {
        new_name.set(fresh(&name, &untrack(taken)));
        chapter.set(name);
        off.set(Default::default());
        held.set(Default::default());
    };

    let pick = move || {
        spawn_local(async move {
            let here = tab.doc_untracked().path.clone();
            // Supplements sit in folders side by side: start in the one above this file's.
            let start = here.rsplitn(3, ['/', '\\']).nth(2).map(str::to_string);
            let Some(path) = api::pick_file("Import from a supplement", start.as_deref()).await else {
                if from.try_with_untracked(|f| f.is_none()).unwrap_or(false) && problem.with_untracked(|p| p.is_none()) {
                    close();
                }
                return;
            };
            problem.set(None);
            checking.set(true);
            let r = api::open_file(&path).await;
            if checking.try_set(false).is_some() {
                return; // closed meanwhile
            }
            let r = r.map_err(|e| (e.message, e.details)).and_then(|d| match import::compatible(&d, &tab.doc_untracked()) {
                Ok(()) => Ok(d),
                Err(m) => Err((m, Vec::new())),
            });
            match r {
                Ok(d) => {
                    let first = import::outline(&d.source).into_iter().next().map(|c| c.key);
                    from.set(Some(d));
                    para.set(None);
                    choose_chapter(first.unwrap_or_default());
                }
                Err(e) => {
                    from.set(None);
                    problem.set(Some(e));
                }
            }
        })
    };
    pick();

    let edit = move || -> Option<ImportEdit> {
        let origin = from.with(|f| f.as_ref().map(|d| Origin { path: d.path.clone(), to: tab.doc().path.clone(), text: d.source.clone() }))?;
        let mut placeholders: Vec<Key> = held.get().into_iter().collect();
        placeholders.sort();
        match place.get_value() {
            None => {
                let mut skip: Vec<Vec<usize>> = off.get().into_iter().collect();
                skip.sort();
                let name = chapter.get();
                (!name.is_empty()).then(|| ImportEdit::Chapter { from: origin, name, new_name: new_name.get().trim().to_string(), skip, placeholders })
            }
            Some((at, after)) => para.get().map(|path| ImportEdit::Paragraph { from: origin, path, at, after, placeholders }),
        }
    };
    let report = Memo::new(move |_| match edit() {
        Some(e) => import::check(&tab.doc().source, &e),
        None => Ok(Report::default()),
    });
    let needs = Memo::new(move |_| report.with(|r| r.as_ref().map(|r| r.needs.clone()).unwrap_or_default()));
    let name_problem = move || {
        if !is_chapter {
            return None;
        }
        let n = new_name.get().trim().to_string();
        if n.is_empty() {
            Some("The chapter needs a name".to_string())
        } else if taken().contains(&n) {
            Some(format!("There's already a chapter named \"{n}\""))
        } else {
            None
        }
    };
    let ready = move || {
        let picked = if is_chapter { !chapter.with(|c| c.is_empty()) } else { para.with(|p| p.is_some()) };
        from.with(|f| f.is_some()) && picked && name_problem().is_none() && report.with(|r| r.is_ok()) && !tab.applying.get()
    };
    let go = move || {
        if !untrack(ready) {
            return;
        }
        if !asking.get_untracked() && needs.with_untracked(|n| !n.is_empty()) {
            asking.set(true);
            return;
        }
        if let Some(edit) = untrack(edit) {
            close();
            apply(tab, Change::Import { edit });
        }
    };

    let tree = move || {
        let name = chapter.get();
        let parts = chapters.with(|c| c.iter().find(|c| c.key == name).map(|c| c.items.clone()).unwrap_or_default());
        let toggle = move |path: Vec<usize>, on: bool| {
            off.update(|o| {
                if on { o.remove(&path); } else { o.insert(path); }
            })
        };
        let all: Vec<Vec<usize>> = parts.iter().map(|p| vec![p.child]).collect();
        view! {
            <div class="pill-all-tools">
                <button type="button" class="small" on:click=move |_| off.set(Default::default())>"Select all"</button>
                <button type="button" class="small" on:click=move |_| off.set(all.iter().cloned().collect())>"Select none"</button>
            </div>
            <div class="pill-all-list import-list">
                {parts.into_iter().map(|p| {
                    let path = StoredValue::new(vec![p.child]);
                    let part_on = move || !off.with(|o| o.contains(&path.get_value()));
                    view! {
                        <label class="import-row import-part">
                            <input type="checkbox" prop:checked=part_on on:change=move |ev| toggle(path.get_value(), event_target_checked(&ev))/>
                            <span class="import-kind">{part_kind(&p.tag)}</span>
                            <span>{part_label(&p)}</span>
                        </label>
                        {p.items.into_iter().map(|b| {
                            let bp = StoredValue::new(vec![p.child, b.child]);
                            view! {
                                <label class="import-row import-block">
                                    <input type="checkbox" disabled=move || !part_on()
                                        prop:checked=move || part_on() && !off.with(|o| o.contains(&bp.get_value()))
                                        on:change=move |ev| toggle(bp.get_value(), event_target_checked(&ev))/>
                                    {(b.tag != "p").then(|| view! { <span class="import-kind">{crate::block_form::tag_name(&b.tag)}</span> })}
                                    <span>{b.label}</span>
                                </label>
                            }
                        }).collect_view()}
                    }
                }).collect_view()}
            </div>
        }
    };
    let paragraphs = move || {
        view! {
            <div class="pill-all-list import-list">
                {chapters.get().into_iter().map(|c| {
                    let cc = c.child;
                    view! {
                        <div class="import-row import-part">{c.label}</div>
                        {c.items.into_iter().filter(|p| p.items.iter().any(|b| b.tag == "p")).map(|p| view! {
                            <div class="import-row import-sub">{part_label(&p)}</div>
                            {p.items.into_iter().filter(|b| b.tag == "p").map(|b| {
                                let path = StoredValue::new(vec![cc, p.child, b.child]);
                                view! {
                                    <label class="import-row import-block">
                                        <input type="radio" name="import-p" prop:checked=move || para.with(|x| x.as_ref() == Some(&path.get_value()))
                                            on:change=move |_| { held.set(Default::default()); para.set(Some(path.get_value())); }/>
                                        <span>{if b.label.is_empty() { "(empty paragraph)".to_string() } else { b.label }}</span>
                                    </label>
                                }
                            }).collect_view()}
                        }).collect_view()}
                    }
                }).collect_view()}
            </div>
        }
    };

    let need_row = move |n: Need| {
        let key = StoredValue::new((n.kind.clone(), n.id.clone()));
        let is_held = move || !n.can_import || (n.can_placeholder && held.with(|h| h.contains(&key.get_value())));
        // Two boxes, one choice: ticking either (or clearing the other) decides it.
        let decide = move |hold: bool| {
            held.update(|h| {
                if hold { h.insert(key.get_value()); } else { h.remove(&key.get_value()); }
            })
        };
        let fixed = !n.can_import || !n.can_placeholder;
        let why = if !n.can_import {
            "Only its text names it, so it can't come along"
        } else if !n.can_placeholder {
            "Something else that's imported needs the real one"
        } else {
            ""
        };
        view! {
            <div class="import-need" data-need=format!("{}:{}", n.kind, n.id)>
                <div><span class="import-kind">{kind_name(&n.kind)}</span>" "<code>{n.id.clone()}</code> " " <span class="hint">{n.label.clone()}</span></div>
                <label title=why><input type="checkbox" disabled=fixed prop:checked=move || !is_held() on:change=move |ev| decide(!event_target_checked(&ev))/>"Import data element"</label>
                <label title=why><input type="checkbox" disabled=fixed prop:checked=is_held on:change=move |ev| decide(event_target_checked(&ev))/>"Replace with placeholder"</label>
            </div>
        }
    };

    view! {
        <div class="modal-backdrop" on:keydown=move |ev: leptos::ev::KeyboardEvent| if ev.key() == "Escape" { close() }>
            <div class="modal pill-all import-modal">
                <h2>{if is_chapter { "Import a chapter" } else { "Import a paragraph" }}</h2>
                {move || checking.get().then(|| view! { <p class="hint">"Checking the file against the schema…"</p> })}
                {move || problem.get().map(|(m, details)| view! {
                    <p class="problem">{m}</p>
                    <ul class="details">{details.into_iter().map(|d| view! { <li>{d}</li> }).collect_view()}</ul>
                })}
                <Show when=move || !asking.get()>
                    <div class="import-from">
                        {move || from.with(|f| f.as_ref().map(|d| view! { <span>"From " <code>{d.path.clone()}</code></span> }))}
                        <button type="button" class="small" disabled=move || checking.get() on:click=move |_| pick()>"Choose another file…"</button>
                    </div>
                    {move || from.with(|f| f.is_some()).then(|| {
                        if chapters.with(|c| c.is_empty()) {
                            view! { <p class="hint">"That supplement has no chapters."</p> }.into_any()
                        } else if is_chapter {
                            view! {
                                <div class="field-row">
                                    <label class="field">
                                        <span class="field-label">"Chapter"</span>
                                        <select on:change=move |ev| choose_chapter(event_target_value(&ev))>
                                            {chapters.get().into_iter().map(|c| {
                                                let k = c.key.clone();
                                                view! { <option value=c.key.clone() selected=move || chapter.with(|x| *x == k)>{if c.label.is_empty() { c.key.clone() } else { c.label }}</option> }
                                            }).collect_view()}
                                        </select>
                                    </label>
                                    <label class="field">
                                        <span class="field-label">"Name here"</span>
                                        <input type="text" prop:value=move || new_name.get() on:input=move |ev| new_name.set(event_target_value(&ev))/>
                                    </label>
                                </div>
                                {move || name_problem().map(|p| view! { <p class="problem">{p}</p> })}
                                {tree}
                            }.into_any()
                        } else {
                            view! { {paragraphs} }.into_any()
                        }
                    })}
                </Show>
                <Show when=move || asking.get()>
                    <p>"This supplement doesn't have these. Bring each one along, or leave a placeholder, which prints as TBD."</p>
                    <div class="pill-all-list import-needs">{move || needs.get().into_iter().map(need_row).collect_view()}</div>
                </Show>
                {move || report.with(|r| match r {
                    Err(e) => Some(view! { <p class="problem">{e.clone()}</p> }.into_any()),
                    Ok(r) if !r.differs.is_empty() => {
                        let ids = r.differs.iter().map(|(_, i)| i.clone()).collect::<Vec<_>>().join(", ");
                        Some(view! { <p class="hint warn-text">{format!("Already here, but not the same; this supplement's own will be used: {ids}")}</p> }.into_any())
                    }
                    Ok(_) => None,
                })}
                <div class="buttons">
                    {move || asking.get().then(|| view! { <button type="button" on:click=move |_| asking.set(false)>"Back"</button> })}
                    <button type="button" on:click=move |_| close()>"Cancel"</button>
                    <button type="button" class="primary" disabled=move || !ready() on:click=move |_| go()>
                        {move || if !asking.get() && needs.with(|n| !n.is_empty()) { "Next" } else { "Import" }}
                    </button>
                </div>
            </div>
        </div>
    }
    .into_any()
}

fn part_kind(tag: &str) -> &'static str {
    match tag {
        "section" => "Section",
        "sidebar" => "Sidebar",
        other => crate::block_form::tag_name(other),
    }
}

fn part_label(p: &Item) -> String {
    if p.label.is_empty() { p.key.clone() } else { p.label.clone() }
}
