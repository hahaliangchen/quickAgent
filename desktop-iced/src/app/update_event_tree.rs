use crate::{QuickAgentApp, state::*};
use iced::Task;
use serde_json::{Value, json};

impl QuickAgentApp {
    pub(super) fn update_event_tree(&mut self, action: TreeAction) -> Task<Message> {
        let tree = &mut self.state.event_tree;
        match action {
            TreeAction::Loaded(generation, result) => {
                if generation != tree.generation
                    || self.state.active_modal != Some(ModalKind::EventTree)
                {
                    return Task::none();
                }
                tree.loading = false;
                match result {
                    Ok(page) if page["task_id"] == tree.task => tree.page = page,
                    Ok(_) => tree.error = Some("会话已切换，请刷新".into()),
                    Err(error) => tree.error = Some(error),
                }
                return Task::none();
            }
            TreeAction::Open(task) => {
                tree.task = task;
                tree.path = vec![json!({"tree_id":"session"})];
                self.state.active_modal = Some(ModalKind::EventTree);
            }
            TreeAction::Refresh => tree.path = vec![json!({"tree_id":"session"})],
            TreeAction::Back => {
                if tree.path.len() <= 1 {
                    return Task::none();
                }
                tree.path.pop();
            }
            TreeAction::Go(args) => {
                if tree.loading || args["task_id"] != tree.task {
                    return Task::none();
                }
                if let Some(previous) = tree.path.last_mut() {
                    previous["snapshot_seq"] = tree.page["snapshot_seq"].clone();
                }
                tree.path.push(args);
            }
        }
        tree.generation = tree.generation.wrapping_add(1);
        let generation = tree.generation;
        let task = tree.task.clone();
        let args = tree.path.last().cloned().unwrap_or_default();
        tree.page = Value::Null;
        tree.error = None;
        tree.loading = false;
        let Some(client) = self.state.client.clone() else {
            tree.error = Some("内核未连接".into());
            return Task::none();
        };
        tree.loading = true;
        Task::perform(
            async move {
                tokio::task::spawn_blocking(move || -> Result<Value,String> {
                if let Some(seq)=args["event_seq"].as_i64(){
                    let item=client.get_task_event(&task,seq).map_err(|e|e.to_string())?;
                    let raw=serde_json::to_string_pretty(&item.data).map_err(|e|e.to_string())?;
                    let mut preview:String=raw.chars().take(10000).collect();
                    if preview.len()<raw.len(){preview.push_str("\n… 已截取前 10000 字符");}
                    Ok(json!({"task_id":task,"detail":preview,"event_type":item.event_type,"seq":seq}))
                }else{
                    client.event_tree(&task,&args).map_err(|e|e.to_string())
                }
            }).await.unwrap_or_else(|e|Err(e.to_string()))
            },
            move |result| Message::EventTree(TreeAction::Loaded(generation, result)),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn event_tree_rejects_late_and_foreign_pages() {
        let mut app = QuickAgentApp::boot_headless(iced::Size::new(1100., 730.), 1.);
        let _ = app.update_event_tree(TreeAction::Open("first".into()));
        let first = app.state.event_tree.generation;
        let _ = app.update_event_tree(TreeAction::Open("second".into()));
        let _ = app.update_event_tree(TreeAction::Loaded(first, Ok(json!({"task_id":"first"}))));
        assert!(app.state.event_tree.page.is_null());
        let _ = app.update_event_tree(TreeAction::Go(
            json!({"task_id":"first","tree_id":"turn:1"}),
        ));
        assert_eq!(app.state.event_tree.path.len(), 1);
        app.state.event_tree.page = json!({"snapshot_seq":5});
        let _ = app.update_event_tree(TreeAction::Go(
            json!({"task_id":"second","tree_id":"turn:3"}),
        ));
        assert_eq!(app.state.event_tree.path[0]["snapshot_seq"], 5);
        let _ = app.update_event_tree(TreeAction::Back);
        assert_eq!(app.state.event_tree.path.len(), 1);
    }
}
