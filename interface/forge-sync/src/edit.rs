//! One hosted commit. A dialog's typed operations travel and land together.
use crate::Refusal;
use crate::inverse::inverse_known;
use forge_agent::json::Json;
use forge_lang::edit::{At, apply_at, apply_known};
use forge_lang::error::{Error, Literal, Op, ParamKey};

#[derive(Clone, Debug, PartialEq)]
pub enum Edit {
    One(Op),
    Batch(Vec<Op>),
}

impl From<Op> for Edit {
    fn from(op: Op) -> Self {
        Self::One(op)
    }
}

impl Edit {
    pub fn ops(&self) -> &[Op] {
        match self {
            Self::One(op) => std::slice::from_ref(op),
            Self::Batch(ops) => ops,
        }
    }

    pub fn json(&self) -> Json {
        match self {
            Self::One(op) => op.json(),
            Self::Batch(ops) => Json::Arr(ops.iter().map(Op::json).collect()),
        }
    }

    pub fn from_json(j: &Json) -> Option<Self> {
        match j {
            Json::Arr(ops) if !ops.is_empty() => {
                Some(Self::Batch(ops.iter().map(Op::from_json).collect::<Option<_>>()?))
            }
            _ => Op::from_json(j).map(Self::One),
        }
    }

    pub fn apply(&self, src: &str, at: &At) -> Result<String, Error> {
        match self {
            Self::One(op) => apply_at(src, op, at),
            Self::Batch(ops) => ops
                .iter()
                .try_fold(src.to_owned(), |text, op| apply_at(&text, op, at)),
        }
    }

    /// [`apply`](Self::apply), and the exact inverse of what it did (None if any op has none):
    /// one pass over the group's intermediate texts, so the inverse costs a parse per op more
    /// than the apply, not three. `known` are `src`'s params, from an evaluation of it already made
    /// ([`forge_lang::edit::param_values`]): the first op is applied, and inverted, without
    /// evaluating `src` again; a group's later ops, on texts nothing evaluated, as `apply`.
    pub fn apply_inverse(
        &self,
        src: &str,
        at: &At,
        known: &[(ParamKey, Option<Literal>)],
    ) -> Result<(String, Option<Self>), Error> {
        match self {
            Self::One(op) => {
                let text = apply_known(src, op, at, known)?;
                let inv = inverse_known(src, op, &text, Some(known)).map(Self::One);
                Ok((text, inv))
            }
            Self::Batch(ops) => {
                let mut text = src.to_owned();
                let mut undo = Some(Vec::with_capacity(ops.len()));
                for (k, op) in ops.iter().enumerate() {
                    let first = (k == 0).then_some(known);
                    let next = match first {
                        Some(known) => apply_known(&text, op, at, known)?,
                        None => apply_at(&text, op, at)?,
                    };
                    // each step's inverse is exact on its own texts, so the reversed list is
                    // exact on the group's
                    undo = undo.and_then(|mut u| {
                        u.push(inverse_known(&text, op, &next, first)?);
                        Some(u)
                    });
                    text = next;
                }
                let inv = undo.map(|mut u| {
                    u.reverse();
                    Self::Batch(u)
                });
                Ok((text, inv))
            }
        }
    }

    pub(crate) fn checked(&self, src: &str) -> Result<String, Error> {
        match self {
            Self::One(op) => forge_lang::edit::apply_checked(src, op).map(|(text, _)| text),
            Self::Batch(ops) => forge_lang::edit::apply_all_checked(src, ops),
        }
    }

    pub(crate) fn check_limits(&self) -> Result<(), Refusal> {
        if self.ops().is_empty() {
            return Err(Refusal::Invalid {
                why: "an edit must contain an operation".into(),
            });
        }
        if self.ops().len() > crate::MAX_GROUP {
            return Err(Refusal::Invalid {
                why: format!(
                    "this edit has {} operations, and one shared edit holds at most {}. Make it in \
                     smaller steps.",
                    self.ops().len(),
                    crate::MAX_GROUP
                ),
            });
        }
        self.ops().iter().try_for_each(crate::check_limits)
    }
}
