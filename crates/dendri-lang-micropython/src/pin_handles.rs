//! Lower fixed hardware handle initialization to numeric pins and ASL I/O calls.

use super::{
    MpyParser, eval_const_int, extract_pin_ctor_args, extract_pwm_ctor_args, pin_config,
    simplify_pin_bool_arg,
};
use dendri_ast::{
    CallArg, Expr, ExprKind, LValue, NodeId, ObKind, PouBody, PouKind, Stmt, StmtKind, TypeRef,
};
use dendri_span::Span;
use std::collections::{BTreeMap, BTreeSet};

impl MpyParser<'_> {
    pub(super) fn lower_startup_hardware(&mut self) {
        let empty_lists: BTreeSet<&str> = self
            .data
            .iter()
            .filter(|data| matches!(data.ty, TypeRef::Array { len: 0, .. }))
            .map(|data| data.name.as_str())
            .collect();
        let global_names: BTreeSet<&str> =
            self.data.iter().map(|data| data.name.as_str()).collect();
        let mut arrays = BTreeMap::new();
        let mut pwm = BTreeSet::new();
        let mut next_id = self.next_id;
        let mut new_id = || {
            let id = NodeId::new(format!("mpy_{next_id:04}"));
            next_id = next_id.saturating_add(1);
            id
        };
        for pou in &mut self.pous {
            if !matches!(
                pou.kind,
                PouKind::Ob {
                    ob: ObKind::Startup
                }
            ) {
                continue;
            }
            if let PouBody::Statements(stmts) = &mut pou.body {
                let mut lowered = Vec::new();
                for mut stmt in std::mem::take(stmts) {
                    let pwm_freq = lower_pwm_binding(&mut stmt, &global_names, &mut pwm);
                    lower_pin_array_loop(&mut stmt, &empty_lists, &mut arrays, &mut new_id);
                    lowered.push(stmt);
                    if let Some((name, frequency, span)) = pwm_freq {
                        lowered.push(Stmt::new(
                            new_id(),
                            io_call("PWM_SET_FREQ", [ident(name, span), frequency]),
                            span,
                        ));
                    }
                }
                *stmts = lowered;
            }
        }
        self.next_id = next_id;
        for data in &mut self.data {
            if let Some(size) = arrays.get(&data.name)
                && let TypeRef::Array { len, .. } = &mut data.ty
            {
                *len = *size;
            }
        }
        if arrays.is_empty() && pwm.is_empty() {
            return;
        }
        self.imports.insert("std.mpy.*".to_owned());
        for pou in &mut self.pous {
            if let PouBody::Statements(stmts) = &mut pou.body {
                lower_pin_writes(stmts, &arrays, &pwm);
            }
        }
    }
}

fn lower_pwm_binding(
    stmt: &mut Stmt,
    globals: &BTreeSet<&str>,
    handles: &mut BTreeSet<String>,
) -> Option<(String, Expr, Span)> {
    let StmtKind::Assign {
        target: LValue::Var { name, .. },
        value,
    } = &mut stmt.kind
    else {
        return None;
    };
    let ExprKind::Call { callee, args } = &value.kind else {
        return None;
    };
    if callee != "PWM"
        || !globals.contains(name.as_str())
        || args.len() > 2
        || args
            .iter()
            .skip(1)
            .any(|arg| arg.name.as_deref().is_some_and(|name| name != "freq"))
    {
        return None;
    }
    let (pin, freq) = extract_pwm_ctor_args(args)?;
    handles.insert(name.clone());
    *value = pin;
    freq.map(|freq| (name.clone(), freq, stmt.span))
}

fn lower_pin_array_loop(
    stmt: &mut Stmt,
    empty_lists: &BTreeSet<&str>,
    arrays: &mut BTreeMap<String, u32>,
    new_id: &mut impl FnMut() -> NodeId,
) {
    let StmtKind::For {
        counter,
        from,
        to,
        inclusive: false,
        step,
        body,
    } = &mut stmt.kind
    else {
        return;
    };
    let Some(size) = eval_const_int(to)
        .and_then(|n| u32::try_from(n).ok())
        .filter(|&n| n > 0)
    else {
        return;
    };
    if eval_const_int(from) != Some(0) || eval_const_int(step) != Some(1) {
        return;
    }
    let Some(bindings) = body
        .iter()
        .map(|stmt| pin_append(stmt, empty_lists))
        .collect::<Option<Vec<_>>>()
    else {
        return;
    };
    let unique: BTreeSet<_> = bindings.iter().map(|(name, ..)| name.as_str()).collect();
    if unique.len() != bindings.len() || unique.iter().any(|name| arrays.contains_key(*name)) {
        return;
    }
    let mut lowered = Vec::new();
    for (mut stmt, (name, pin, mode, pull)) in std::mem::take(body).into_iter().zip(bindings) {
        let span = stmt.span;
        let index = ident(counter.clone(), span);
        let target = LValue::Index {
            base: Box::new(LValue::Var {
                name: name.clone(),
                span,
            }),
            index: Box::new(index.clone()),
            span,
        };
        let receiver = Expr::new(
            ExprKind::Index {
                base: Box::new(ident(name.clone(), span)),
                index: Box::new(index),
            },
            span,
        );
        stmt.kind = StmtKind::Assign { target, value: pin };
        lowered.push(stmt);
        lowered.push(Stmt::new(
            new_id(),
            pin_config(receiver, mode, pull, span),
            span,
        ));
        arrays.insert(name, size);
    }
    *body = lowered;
}

fn pin_append(stmt: &Stmt, empty_lists: &BTreeSet<&str>) -> Option<(String, Expr, i128, i128)> {
    let StmtKind::MethodCall {
        receiver: LValue::Var { name, .. },
        method,
        args,
    } = &stmt.kind
    else {
        return None;
    };
    if method != "append" || !empty_lists.contains(name.as_str()) {
        return None;
    }
    let [
        CallArg {
            value:
                Expr {
                    kind: ExprKind::Call { callee, args },
                    ..
                },
            ..
        },
    ] = args.as_slice()
    else {
        return None;
    };
    if callee != "Pin" || args.len() != 2 || args.iter().any(|arg| arg.name.is_some()) {
        return None;
    }
    let (pin, config) = extract_pin_ctor_args(args)?;
    let (mode, pull) = config?;
    Some((name.clone(), pin, mode, pull))
}

fn lower_pin_writes(stmts: &mut [Stmt], arrays: &BTreeMap<String, u32>, pwm: &BTreeSet<String>) {
    for stmt in stmts {
        match &mut stmt.kind {
            StmtKind::MethodCall {
                receiver,
                method,
                args,
            } => {
                let [value] = args.as_slice() else { continue };
                match (receiver, method.as_str()) {
                    (LValue::Index { base, index, span }, "value")
                        if let LValue::Var { name, .. } = base.as_ref()
                            && arrays.contains_key(name) =>
                    {
                        let pin = Expr::new(
                            ExprKind::Index {
                                base: Box::new(ident(name.clone(), *span)),
                                index: index.clone(),
                            },
                            *span,
                        );
                        let high = simplify_pin_bool_arg(value.value.clone());
                        stmt.kind = io_call("DIGITAL_WRITE", [pin, high]);
                    }
                    (LValue::Var { name, span }, method @ ("freq" | "duty_u16"))
                        if pwm.contains(name) =>
                    {
                        let callee = if method == "freq" {
                            "PWM_SET_FREQ"
                        } else {
                            "PWM_WRITE_U16"
                        };
                        stmt.kind =
                            io_call(callee, [ident(name.clone(), *span), value.value.clone()]);
                    }
                    _ => {}
                }
            }
            StmtKind::If {
                then_body,
                elif_arms,
                else_body,
                ..
            } => {
                lower_pin_writes(then_body, arrays, pwm);
                for arm in elif_arms {
                    lower_pin_writes(&mut arm.body, arrays, pwm);
                }
                lower_pin_writes(else_body, arrays, pwm);
            }
            StmtKind::For { body, .. } | StmtKind::While { body, .. } => {
                lower_pin_writes(body, arrays, pwm)
            }
            StmtKind::Switch { cases, default, .. } => {
                for case in cases {
                    lower_pin_writes(&mut case.body, arrays, pwm);
                }
                if let Some(body) = default {
                    lower_pin_writes(body, arrays, pwm);
                }
            }
            StmtKind::Assign { .. }
            | StmtKind::Call { .. }
            | StmtKind::FbInvoke { .. }
            | StmtKind::Wait { .. }
            | StmtKind::Return { .. }
            | StmtKind::Break
            | StmtKind::Continue
            | StmtKind::Foreign { .. } => {}
        }
    }
}

fn ident(name: String, span: Span) -> Expr {
    Expr::new(ExprKind::Ident(name), span)
}

fn io_call(callee: &str, values: impl IntoIterator<Item = Expr>) -> StmtKind {
    StmtKind::Call {
        callee: callee.to_owned(),
        args: values
            .into_iter()
            .map(|value| CallArg {
                name: None,
                span: value.span,
                value,
            })
            .collect(),
    }
}
