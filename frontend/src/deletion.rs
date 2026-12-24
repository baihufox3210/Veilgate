//! What a delete removes, and how the confirmation puts it.

use crate::types::Conversation;

#[derive(Clone, Debug, PartialEq)]
pub enum Deletion {
    Conversations(Vec<String>),
    /// Exchanges of one conversation.
    Turns(String, Vec<String>),
}

fn count(number: usize, one: &str, many: &str) -> String {
    if number == 1 {
        format!("1 {one}")
    } else {
        format!("{number} {many}")
    }
}

impl Deletion {
    /// The title and the text of the confirmation.
    pub fn describe(&self, conversations: &[Conversation], signed_in: bool) -> (String, String) {
        let place = if signed_in {
            "on every device"
        } else {
            "in this browser"
        };
        match self {
            Deletion::Conversations(ids) => {
                let chosen: Vec<&Conversation> = conversations
                    .iter()
                    .filter(|c| ids.contains(&c.id))
                    .collect();
                let role = |owner: bool| {
                    chosen
                        .iter()
                        .filter_map(|c| c.shared.as_ref())
                        .filter(|s| (s.role == "owner") == owner)
                        .count()
                };
                let (owned, joined) = (role(true), role(false));
                let own = chosen.len() - joined;
                let title = match (own, joined) {
                    (0, 1) => "Leave this shared chat?".to_string(),
                    (0, _) => format!("Leave {joined} shared chats?"),
                    (1, 0) => format!("Delete “{}”?", chosen[0].title),
                    _ => format!("Delete {} conversations?", chosen.len()),
                };
                let mut text = Vec::new();
                if own > 0 {
                    text.push(format!(
                        "{} removed {place}. This cannot be undone.",
                        if own == 1 { "It is" } else { "They are" }
                    ));
                }
                if owned > 0 {
                    text.push(if chosen.len() == 1 {
                        "You own this shared chat, so its other members lose it too.".to_string()
                    } else {
                        format!(
                            "{} you own, so the other members lose {} too.",
                            count(owned, "is a shared chat", "are shared chats"),
                            if owned == 1 { "it" } else { "them" }
                        )
                    });
                }
                if joined > 0 {
                    text.push(if own == 0 {
                        "It disappears from your list; the other members keep it.".to_string()
                    } else {
                        format!(
                            "You leave {}; the other members keep {}.",
                            count(joined, "shared chat", "shared chats"),
                            if joined == 1 { "it" } else { "them" }
                        )
                    });
                }
                (title, text.join(" "))
            }
            Deletion::Turns(id, turns) => {
                let title = if turns.len() == 1 {
                    "Delete this message and its answer?".to_string()
                } else {
                    format!("Delete {} messages and their answers?", turns.len())
                };
                let target = conversations.iter().find(|c| &c.id == id);
                let shared = target.is_some_and(|c| c.shared.is_some());
                let everything = target.is_some_and(|c| c.without_turns(turns).turns.is_empty());
                let mut text = format!("They are removed {place}. This cannot be undone.");
                if shared {
                    text.push_str(" The other members of this shared chat lose them too.");
                } else if everything {
                    text.push_str(" Nothing else is left in this conversation, so it goes too.");
                }
                (title, text)
            }
        }
    }

    /// The conversations that are left.
    pub fn apply(&self, conversations: Vec<Conversation>, now: f64) -> Vec<Conversation> {
        match self {
            Deletion::Conversations(ids) => conversations
                .into_iter()
                .filter(|c| !ids.contains(&c.id))
                .collect(),
            Deletion::Turns(id, turns) => conversations
                .into_iter()
                .filter_map(|c| {
                    if &c.id != id {
                        return Some(c);
                    }
                    let left = Conversation {
                        updated_at: now,
                        ..c.without_turns(turns)
                    };
                    (!left.turns.is_empty() || left.shared.is_some()).then_some(left)
                })
                .collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::types::{ConversationTurn, SharedInfo};

    fn conversation(id: &str, turns: &[&str], role: Option<&str>) -> Conversation {
        Conversation {
            id: id.into(),
            title: format!("About {id}"),
            turns: turns
                .iter()
                .map(|t| ConversationTurn {
                    id: t.to_string(),
                    ..Default::default()
                })
                .collect(),
            shared: role.map(|role| SharedInfo {
                role: role.into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    fn strings(items: &[&str]) -> Vec<String> {
        items.iter().map(|i| i.to_string()).collect()
    }

    fn ids(items: &[Conversation]) -> Vec<&str> {
        items.iter().map(|c| c.id.as_str()).collect()
    }

    #[test]
    fn several_conversations_go_at_once() {
        let all = vec![
            conversation("a", &["1"], None),
            conversation("b", &["2"], None),
            conversation("c", &["3"], None),
        ];
        let deletion = Deletion::Conversations(strings(&["a", "c"]));
        assert_eq!(deletion.describe(&all, true).0, "Delete 2 conversations?");
        assert_eq!(ids(&deletion.apply(all, 5.0)), ["b"]);
    }

    #[test]
    fn deleting_every_exchange_deletes_the_conversation_unless_it_is_shared() {
        let all = vec![
            conversation("a", &["1", "2"], None),
            conversation("b", &["1", "2"], Some("member")),
        ];
        let own = Deletion::Turns("a".into(), strings(&["1", "2"]));
        assert!(own.describe(&all, true).1.contains("it goes too"));
        assert_eq!(ids(&own.apply(all.clone(), 5.0)), ["b"]);
        let shared = Deletion::Turns("b".into(), strings(&["1", "2"]));
        assert!(shared.describe(&all, true).1.contains("other members"));
        assert_eq!(ids(&shared.apply(all, 5.0)), ["a", "b"]);
    }

    #[test]
    fn some_exchanges_leave_the_rest_in_place() {
        let all = vec![conversation("a", &["1", "2", "3"], None)];
        let left = Deletion::Turns("a".into(), strings(&["1", "3"])).apply(all, 5.0);
        assert_eq!(left[0].turns.len(), 1);
        assert_eq!(left[0].turns[0].id, "2");
        assert_eq!(left[0].updated_at, 5.0);
    }

    #[test]
    fn the_confirmation_says_who_else_loses_a_shared_chat() {
        let all = vec![
            conversation("mine", &["1"], None),
            conversation("owned", &["1"], Some("owner")),
            conversation("joined", &["1"], Some("member")),
        ];
        let (title, text) =
            Deletion::Conversations(strings(&["mine", "owned", "joined"])).describe(&all, true);
        assert_eq!(title, "Delete 3 conversations?");
        assert!(text.contains("1 is a shared chat you own"), "{text}");
        assert!(text.contains("You leave 1 shared chat"), "{text}");
        let (title, text) = Deletion::Conversations(strings(&["joined"])).describe(&all, true);
        assert_eq!(title, "Leave this shared chat?");
        assert!(!text.contains("cannot be undone"), "{text}");
    }
}
