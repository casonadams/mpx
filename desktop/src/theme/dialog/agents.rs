//! Agent setup is an explicit, local action. Never derive target paths from
//! a connected host, a program title or the focused pane's directory.
use super::*;
use mpx::rex::cli::{AgentPlan, AgentScope, AgentStatus};
use std::collections::BTreeSet;

#[derive(Clone, Copy, PartialEq)]
enum Step {
    Ready,
    Busy,
    Select,
    Review,
}

#[derive(Clone, Copy)]
struct Setup {
    root: Owner,
    scope: Stored<AgentScope>,
    step: Signal<Step>,
    agents: Stored<Vec<AgentStatus>>,
    selected: Signal<BTreeSet<&'static str>>,
    naming: Signal<Option<bool>>,
    plan: Stored<Option<AgentPlan>>,
    feedback: Signal<String>,
}

pub(super) fn page(ui: Ui) -> View {
    let content = section("Coding Agents");
    let Some(scope) = ui.options.with(|o| o.agents.clone()) else {
        return content.child(hint("A local home directory is required for setup."));
    };
    let setup = Setup {
        root: Owner::current(),
        scope: stored(scope),
        step: signal(Step::Ready),
        agents: stored(Vec::new()),
        selected: signal(BTreeSet::new()),
        naming: signal(None),
        plan: stored(None),
        feedback: signal(String::new()),
    };
    content
        .child(hint("Install a guide and supported startup hooks on this computer. Agents need mpx on their PATH."))
        .child(dynamic(move || match setup.step.get() {
            Step::Ready => view().items_start().child(button("Check for agents", true, move || setup.refresh(None))),
            Step::Busy => view().child(hint("Checking local files…")),
            Step::Select => setup.select(),
            Step::Review => setup.review(),
        }))
        .child(text(move || setup.feedback.get()).text_size(px(12.)).text_color(paint(TEXT)))
}

impl Setup {
    fn refresh(self, plan: Option<AgentPlan>) {
        if self.step.get_untracked() == Step::Busy {
            return;
        }
        let applied = plan.is_some();
        self.step.set(Step::Busy);
        self.feedback.set(String::new());
        let scope = self.scope.get();
        self.root.run(move || {
            spawn(async move {
                let result = crate::state::runtime()
                    .spawn_blocking(move || {
                        let result = plan.map(AgentPlan::apply).transpose();
                        (scope.inspect(), result)
                    })
                    .await;
                let Ok((rows, result)) = result else {
                    self.feedback
                        .set("Could not check local integrations.".into());
                    self.step.set(Step::Ready);
                    return;
                };
                self.selected
                    .set(rows.iter().filter(|a| a.detected).map(|a| a.id).collect());
                self.agents.replace(rows);
                self.naming.set(None);
                self.feedback.set(match result {
                    Err(error) => error.message,
                    Ok(_) if applied => {
                        "Agent settings updated. Restart the selected agents to use the changes."
                            .into()
                    }
                    _ => String::new(),
                });
                self.step.set(Step::Select);
            });
        });
    }

    fn preview(self, remove: bool) {
        if self.step.get_untracked() != Step::Select {
            return;
        }
        self.feedback.set(String::new());
        self.step.set(Step::Busy);
        let scope = self.scope.get();
        let ids: Vec<_> = self.selected.get_untracked().into_iter().collect();
        let naming = self.naming.get_untracked();
        self.root.run(move || {
            spawn(async move {
                let result = crate::state::runtime()
                    .spawn_blocking(move || scope.preview(&ids, remove, naming))
                    .await;
                let message = match result {
                    Ok(Ok(plan)) if plan.changes().next().is_some() => {
                        self.plan.replace(Some(plan));
                        self.step.set(Step::Review);
                        return;
                    }
                    Ok(Ok(_)) => "No changes needed.".into(),
                    Ok(Err(error)) if error.message.contains("existing rex skill differs") => {
                        "An existing guide differs. Deselect the affected agents or inspect the guide in the CLI.".into()
                    }
                    Ok(Err(error)) => error.message,
                    Err(_) => "Could not prepare changes.".into(),
                };
                self.feedback.set(message);
                self.step.set(Step::Select);
            });
        });
    }

    fn select(self) -> View {
        let mut list = view().gap(px(6.)).child(hint(
            "Detected agents start selected. Check the affected files before applying.",
        ));
        for agent in self.agents.get() {
            let id = agent.id;
            let name = match id {
                "claude" => "Claude Code",
                "codex" => "Codex",
                "opencode" => "OpenCode",
                _ => "Pi",
            };
            let mut status = if agent.detected {
                "Detected"
            } else {
                "Not detected"
            }
            .to_owned();
            let guide = match agent.guide {
                "foreign" => "from another installation",
                "current" => "installed",
                "outdated" => "modified",
                other => other,
            };
            status.push_str(&format!(" · Guide {guide}"));
            if let Some(hook) = agent.hook {
                status.push_str(&format!(" · Hook {hook}"));
            }
            if agent.guide == "current" && agent.naming {
                status.push_str(" · Session naming on");
            }
            list = list
                .child(switch(
                    name,
                    move || self.selected.with(|s| s.contains(id)),
                    move || {
                        self.feedback.set(String::new());
                        self.selected.update(|s| {
                            if !s.remove(id) {
                                s.insert(id);
                            }
                        });
                    },
                ))
                .child(text(status).text_size(px(12.)).text_color(paint(MUTED)));
        }
        list.child(choices(
            "Let agents name sessions",
            [(None, "Keep"), (Some(true), "On"), (Some(false), "Off")],
            move || self.naming.get(),
            move |value| self.naming.set(value),
        ))
        .child(hint(
            "Codex, OpenCode and Pi share one guide. Removing it affects all three.",
        ))
        .child(
            view()
                .flex_row()
                .flex_wrap()
                .gap(px(6.))
                .child(button("Preview setup", true, move || self.preview(false)))
                .child(button("Preview removal", false, move || self.preview(true)))
                .child(button("Refresh", false, move || self.refresh(None))),
        )
    }

    fn review(self) -> View {
        let mut changes = section("Review local files");
        self.plan.with(|plan| {
            if let Some(plan) = plan {
                for (action, path) in plan.changes() {
                    let path = path.to_string_lossy();
                    let label = if displayable_path(&path) {
                        path.into_owned()
                    } else {
                        path.escape_debug().to_string()
                    };
                    changes = changes
                        .child(text(action).text_size(px(12.)).text_color(paint(MUTED)))
                        .child(text(label).text_size(px(13.)).text_color(paint(TEXT)).selectable(true));
                }
            }
            changes
        })
        .child(hint("Codex, OpenCode and Pi share the same guide. Existing third-party guides are preserved."))
        .child(view().flex_row().gap(px(6.))
            .child(button("Cancel", false, move || {
                self.plan.replace(None);
                self.step.set(Step::Select);
            }))
            .child(button("Apply changes", true, move || {
                if self.step.get_untracked() == Step::Review && let Some(plan) = self.plan.replace(None) {
                    self.refresh(Some(plan));
                }
            })))
    }
}
