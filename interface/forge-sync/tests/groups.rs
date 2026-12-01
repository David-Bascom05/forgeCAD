//! Apply-all groups (DESIGN.md §4.2, M5; research/hosted/reviews/m5-groups.md): one op id and
//! one log record, each op rebased through the other clients' ops since the group's base (never
//! through the group itself), checked once on the result, committed whole or refused whole; the
//! caps checked before sending; undo stops at a group with no inverse.

use forge_lang::error::{Literal, Op, ParamKey};
use forge_sync::room::{Conn, Room};
use forge_sync::wire::{Down, Json, Up};
use forge_sync::{Client, Edit, Event, MemStore, Refusal, Sequencer};

const DOC: &str = "\
shared w = 40
shared h = 12
sketch plan(on: xy) {
  o = rect(center: (0, 0), size: (w, 30))
}
base = extrude(plan, h)
sketch tab(on: xy) {
  o = rect(center: (40, 0), size: (8, 8))
}
param lid.t = 2
lid = extrude(tab, t, new: true)
post = extrude(tab, 9, new: true)
";

fn set(name: &str, v: f64) -> Op {
    Op::SetParam {
        param: ParamKey::parse(name).unwrap(),
        value: Literal {
            value: v,
            dim: forge_lang::values::Dim::Length,
        },
    }
}

fn rename(from: &str, to: &str) -> Op {
    Op::Rename {
        from: from.into(),
        to: to.into(),
    }
}

/// A room and its clients, each message through the wire's text form.
struct Hub {
    room: Room,
    st: MemStore,
    clients: Vec<Client>,
    events: Vec<Vec<Event>>,
}

impl Hub {
    fn new(n: usize) -> Hub {
        let mut st = MemStore::default();
        let room = Room::new(Sequencer::open(&mut st, "part.fg", DOC, None).unwrap());
        let clients = (0..n)
            .map(|k| Client::new("part.fg", &format!("u{k}/c"), "t"))
            .collect();
        let mut h = Hub {
            room,
            st,
            clients,
            events: vec![vec![]; n],
        };
        for k in 0..n {
            h.pump(k);
        }
        h
    }

    /// Everything client `k` has to send, and every answer, delivered.
    fn pump(&mut self, k: usize) {
        while !self.clients[k].outbox.is_empty() {
            for up in std::mem::take(&mut self.clients[k].outbox) {
                let up = Up::parse(&up.text()).unwrap();
                let out = match up {
                    Up::Hello { client, seq, .. } => {
                        self.room.join(k as Conn, &client, &format!("u{k}"), seq)
                    }
                    up => self.room.receive(&mut self.st, k as Conn, up).0,
                };
                for (c, d) in out {
                    let d = Down::parse(&d.text()).unwrap();
                    let ev = self.clients[c as usize].receive(d);
                    self.events[c as usize].extend(ev);
                }
            }
        }
    }

    fn converged(&self) -> &str {
        let head = self.room.seq.head();
        for (k, c) in self.clients.iter().enumerate() {
            assert!(c.pending().is_empty(), "client {k} pending");
            assert_eq!(c.text(), head, "client {k}");
        }
        head
    }
}

/// A concurrent Rename rewrites every op of a group that reads the old name (the review found
/// no test where it rewrote two or more), and the group commits as one entry.
#[test]
fn a_concurrent_rename_rewrites_every_op_of_a_group() {
    let mut h = Hub::new(2);
    h.clients[0].edit(rename("w", "width")).unwrap();
    // Bob's dialog, made on the text before Ada's Rename: it reads `w` twice
    let group = vec![
        set("w", 41.0),
        Op::ReplaceFeature {
            id: "base".into(),
            text: "base = extrude(plan, w / 4)".into(),
        },
    ];
    h.clients[1].edit_group(group).unwrap();
    h.pump(0);
    h.pump(1);
    let head = h.converged().to_string();
    assert_eq!(h.room.seq.seq(), 2, "the group is one entry");
    assert!(head.contains("shared width = 41"), "{head}");
    assert!(head.contains("base = extrude(plan, width / 4)"), "{head}");
    assert!(!head.contains(" w "), "{head}");
}

/// `Delete post, Add post`: the group's new `post` is its own; a concurrent Rename of the old
/// `post` moves the Delete (to the renamed feature) and leaves the new one alone.
#[test]
fn a_name_the_group_adds_is_not_moved_by_a_rename_of_the_old_one() {
    let mut h = Hub::new(2);
    h.clients[0].edit(rename("post", "pillar")).unwrap();
    h.clients[1]
        .edit_group(vec![
            Op::DeleteFeature { id: "post".into() },
            Op::AddFeature {
                before: None,
                text: "post = extrude(tab, 3, new: true)".into(),
            },
        ])
        .unwrap();
    h.pump(0);
    h.pump(1);
    let head = h.converged().to_string();
    assert!(!head.contains("pillar"), "the renamed old one is deleted: {head}");
    assert!(head.contains("post = extrude(tab, 3, new: true)"), "{head}");
    assert!(h.events[1].iter().all(|e| !matches!(e, Event::Refused { .. })));
}

/// A group that frees a name and reuses it (`Delete post, Rename lid → post, Suppress post`):
/// its later ops read `post` as the group's, so the concurrent `post → pillar` does not move
/// them (else the Suppress would land on the deleted feature and the group be refused).
#[test]
fn a_name_the_groups_rename_takes_is_the_groups_from_there_on() {
    let mut h = Hub::new(2);
    h.clients[0].edit(rename("post", "pillar")).unwrap();
    h.clients[1]
        .edit_group(vec![
            Op::DeleteFeature { id: "post".into() },
            rename("lid", "post"),
            Op::Suppress { id: "post".into() },
        ])
        .unwrap();
    h.pump(0);
    h.pump(1);
    let head = h.converged().to_string();
    assert!(!head.contains("pillar"), "{head}");
    assert!(head.contains("post = extrude(tab, t"), "lid is now post: {head}");
    assert!(!head.contains("lid ="), "{head}");
    assert!(
        h.events[1].iter().all(|e| !matches!(e, Event::Refused { .. })),
        "{:?}",
        h.events[1]
    );
}

/// A group that cannot commit whole commits nothing: refused at rebase (a Rename race inside
/// it) and at validation of its result.
#[test]
fn a_refused_group_writes_nothing() {
    let mut h = Hub::new(2);
    h.clients[0].edit(rename("h", "height")).unwrap();
    h.clients[1]
        .edit_group(vec![set("w", 41.0), rename("h", "tall")])
        .unwrap();
    h.pump(0);
    h.pump(1);
    let head = h.converged().to_string();
    assert!(head.contains("shared w = 40"), "nothing of the group: {head}");
    assert!(h.events[1].iter().any(|e| matches!(
        e,
        Event::Refused {
            refusal: Refusal::RenameConflict { .. },
            ..
        }
    )));
    // refused at validation: valid ops whose result is not
    let mut st = MemStore::default();
    let mut seq = Sequencer::open(&mut st, "part.fg", DOC, None).unwrap();
    let bad = Edit::Batch(vec![set("w", 41.0), Op::DeleteFeature { id: "plan".into() }]);
    assert!(seq.submit_edit(&mut st, "Ada", "a", 0, 1, &bad).is_err());
    assert_eq!((seq.seq(), seq.head()), (0, DOC));
}

/// A group's inverse is the reversed list of its ops' inverses, computed in the check.
#[test]
fn a_groups_inverse_is_its_ops_inverses_reversed() {
    let mut st = MemStore::default();
    let mut seq = Sequencer::open(&mut st, "part.fg", DOC, None).unwrap();
    let g = Edit::Batch(vec![set("w", 41.0), set("h", 13.0)]);
    let c = seq.submit_edit(&mut st, "Ada", "a", 0, 1, &g).unwrap();
    assert_eq!(
        c.entry.inv,
        Some(Edit::Batch(vec![set("h", 12.0), set("w", 40.0)]))
    );
    seq.submit_edit(&mut st, "Ada", "a", 1, 2, &c.entry.inv.unwrap())
        .unwrap();
    assert_eq!(seq.head(), DOC);
}

/// The review's M3: a group with no inverse (a SetArg in it) is an undo barrier the user is told
/// about, never a silent undo of the edit before it.
#[test]
fn undo_stops_at_a_group_with_no_inverse() {
    let mut h = Hub::new(1);
    h.clients[0].edit(set("h", 13.0)).unwrap();
    h.pump(0);
    h.clients[0]
        .edit_group(vec![
            set("w", 41.0),
            Op::SetArg {
                id: "post".into(),
                arg: "new".into(),
                text: "false".into(),
            },
        ])
        .unwrap();
    h.pump(0);
    for _ in 0..2 {
        match h.clients[0].undo() {
            Some(Err(Refusal::Invalid { why })) => {
                assert!(why.starts_with("Can't undo your last edit"), "{why}")
            }
            r => panic!("{r:?}"),
        }
        h.pump(0);
        let t = h.clients[0].text();
        assert!(t.contains("shared h = 13") && t.contains("shared w = 41"), "{t}");
    }
}

/// The review's M4: the second Undo goes one step further back, it does not redo the first.
#[test]
fn each_undo_goes_one_step_further_back() {
    let mut h = Hub::new(1);
    h.clients[0]
        .edit_group(vec![set("w", 41.0), set("h", 13.0)])
        .unwrap();
    h.pump(0);
    h.clients[0].edit(set("h", 20.0)).unwrap();
    h.pump(0);
    h.clients[0].undo().unwrap().unwrap();
    h.pump(0);
    assert!(h.clients[0].text().contains("shared h = 13"));
    h.clients[0].undo().unwrap().unwrap();
    h.pump(0);
    assert_eq!(h.clients[0].text(), DOC, "the group taken back whole");
    assert!(h.clients[0].undo().is_none());
}

/// The caps (256 ops, 512 KiB), the same before sending and on the server.
#[test]
fn the_caps_are_checked_before_sending_and_on_the_server() {
    let many = Edit::Batch((0..257).map(|k| set("w", 40.0 + k as f64)).collect());
    assert!(forge_sync::check_edit(&many).is_err());
    let at_cap = Edit::Batch((0..256).map(|k| set("w", 40.0 + k as f64)).collect());
    assert!(forge_sync::check_edit(&at_cap).is_ok());
    let big = |k: usize| Op::AddFeature {
        before: None,
        text: format!("shared big{k} = 1 # {}", "x".repeat(200 << 10)),
    };
    let heavy = Edit::Batch((0..3).map(big).collect());
    assert!(matches!(forge_sync::check_edit(&heavy), Err(Refusal::Invalid { why }) if why.contains("KiB")));
    assert!(forge_sync::check_edit(&Edit::Batch(vec![])).is_err());
    let mut st = MemStore::default();
    let mut seq = Sequencer::open(&mut st, "part.fg", DOC, None).unwrap();
    assert!(matches!(
        seq.submit_edit(&mut st, "Ada", "a", 0, 1, &many),
        Err(Refusal::Invalid { .. })
    ));
    assert_eq!(seq.seq(), 0);
    seq.submit_edit(&mut st, "Ada", "a", 0, 2, &at_cap).unwrap();
}

/// The review's M2: one kept edit that cannot be sent is dropped alone on restore, not every
/// kept edit with it.
#[test]
fn a_bad_kept_edit_is_dropped_alone() {
    let ok = |id: u64, v: f64| {
        Up::Op {
            base: 0,
            id,
            op: set("w", v).into(),
        }
        .text()
    };
    let over = Up::Op {
        base: 0,
        id: 2,
        op: Edit::Batch((0..300).map(|k| set("h", k as f64)).collect()),
    }
    .text();
    let saved = forge_sync::wire::write(&Json::obj(vec![
        ("client", "u0/c".into()),
        ("next", 5.0.into()),
        (
            "ops",
            Json::Arr(vec![
                Json::Str(ok(1, 41.0)),
                Json::Str(over),
                "not an op".into(),
                Json::Str(ok(4, 42.0)),
            ]),
        ),
        ("pending_undo", 2.0.into()),
    ]));
    let c = Client::restore("part.fg", "t", &saved).unwrap();
    let ids: Vec<u64> = c.pending().iter().map(|p| p.id).collect();
    assert_eq!(ids, [1, 4]);
}

/// Presence (DESIGN.md §17.10): every member hears who is in the document and what each has
/// open, on a join, a change and a leave; a feature that is not a name is dropped.
#[test]
fn presence_reaches_every_member() {
    let mut h = Hub::new(2);
    h.clients[0].presence(Some("base".into()));
    h.pump(0);
    let last = |h: &Hub, k: usize| {
        h.events[k]
            .iter()
            .rev()
            .find_map(|e| match e {
                Event::Presence(p) => Some(p.clone()),
                _ => None,
            })
            .unwrap()
    };
    assert_eq!(
        last(&h, 1),
        vec![
            ("u0".to_string(), "base".to_string()),
            ("u1".to_string(), String::new())
        ]
    );
    h.clients[1].presence(Some("not a name!".into()));
    h.pump(1);
    assert_eq!(last(&h, 0)[1], ("u1".to_string(), String::new()), "dropped");
    // presence survives a reconnect (said again after the Welcome)
    h.room.leave(0);
    let left = h.room.presence();
    assert_eq!(left.len(), 1);
    h.clients[0].reconnect();
    h.pump(0);
    let up = h.room.presence();
    assert!(
        matches!(&up[0].1, Down::Presence { people } if people.iter().any(|(a, f)| a == "u0" && f == "base"))
    );
}

/// The refusal list: an edit the server refused is kept with its edit and why, for the user.
#[test]
fn refused_edits_are_listed() {
    let mut h = Hub::new(2);
    h.clients[0].edit(rename("w", "width")).unwrap();
    h.clients[1].edit(rename("w", "wide")).unwrap();
    h.pump(0);
    h.pump(1);
    let r = h.clients[1].take_refused();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].edit, Edit::One(rename("w", "wide")));
    assert!(matches!(r[0].refusal, Refusal::RenameConflict { .. }));
    assert!(h.clients[1].take_refused().is_empty(), "taken once");
}

/// Offline from a cold open (DESIGN.md §17.10, Q7): the app opens a part with no connection,
/// its text the server's at the kept seq; edits are made at once; on connecting they go with
/// their real base and are rebased through what others did meanwhile; a refused one is listed.
#[test]
fn edits_made_offline_from_a_cold_open_land_or_are_listed() {
    let mut h = Hub::new(1);
    let (seq, text) = (h.clients[0].seq(), h.clients[0].text().to_string());
    // meanwhile, online: a rename and an edit of h
    h.clients[0].edit(rename("w", "width")).unwrap();
    h.clients[0].edit(set("h", 13.0)).unwrap();
    h.pump(0);
    // a second user, opening their copy (text at `seq`) with no server
    let mut c = Client::offline("part.fg", "u1/c", "t", None, seq, &text).unwrap();
    assert!(!c.joining, "editable at once");
    c.edit(set("w", 44.0)).unwrap(); // the old name: rebased through the rename
    c.edit(rename("h", "height")).unwrap(); // fine
    c.edit(rename("w", "wide")).unwrap(); // w was renamed online first: refused, listed
    c.edit(Op::DeleteFeature {
        id: "nothing_here".into(),
    })
    .unwrap_err(); // refused locally, never sent
    h.clients.push(c);
    h.events.push(vec![]);
    h.pump(1);
    let head = h.converged().to_string();
    assert!(head.contains("shared width = 44"), "{head}");
    assert!(head.contains("shared height = 13"), "{head}");
    assert!(!head.contains("wide"), "{head}");
    let r = h.clients[1].take_refused();
    assert_eq!(r.len(), 1);
    assert_eq!(r[0].edit, Edit::One(rename("w", "wide")));
    assert!(matches!(r[0].refusal, Refusal::RenameConflict { .. }));
}
