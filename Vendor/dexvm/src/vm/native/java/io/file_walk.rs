//! Lazy, permission-checked Kotlin top-down file walk.
use crate::permission::{FilesystemPermission, Permission};
use crate::vm::native::*;
use std::path::PathBuf;

const WALK: &str = "Lkotlin/io/FileTreeWalk;";
const ITERATOR: &str = "Lkotlin/io/FileTreeWalk$FileTreeWalkIterator;";

fn walk(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::File { path });
    alloc(
        vm,
        WALK,
        Native::FileTreeWalk {
            root: path.clone(),
            depth: usize::MAX,
        },
    )
}

fn max_depth(vm: &mut Vm, args: &[JValue]) -> R {
    let depth = args[1].as_int();
    if depth <= 0 {
        return Err(iae(vm, "file walk depth must be positive"));
    }
    require_payload!(vm, args[0] => Native::FileTreeWalk { root, .. });
    alloc(
        vm,
        WALK,
        Native::FileTreeWalk {
            root: root.clone(),
            depth: depth as usize,
        },
    )
}

fn iterator(vm: &mut Vm, args: &[JValue]) -> R {
    require_payload!(vm, args[0] => Native::FileTreeWalk { root, depth });
    alloc(
        vm,
        ITERATOR,
        Native::FileTreeIterator {
            pending: vec![(PathBuf::from(root), 0)],
            next: None,
            depth: *depth,
        },
    )
}

fn has_next(vm: &mut Vm, args: &[JValue]) -> R {
    let iterator = args[0];
    loop {
        vm.check_coroutine_deadlines()?;
        require_payload!(mut vm, iterator => Native::FileTreeIterator { pending, next, depth });
        if next.is_some() {
            return Ok(JValue::Int(1));
        }
        let Some((path, level)) = pending.pop() else {
            return Ok(JValue::Int(0));
        };
        let can_descend = level < *depth;
        let waiting = pending.len();
        vm.arena.update_payload_size(iterator.as_obj());
        let text = path.to_string_lossy().into_owned();
        check_native_permission(
            vm,
            &Permission::Filesystem(FilesystemPermission::ReadPath(text.clone())),
        )?;
        let Ok(metadata) = std::fs::symlink_metadata(&path) else {
            continue;
        };
        let mut children = Vec::new();
        let mut path_bytes = 0usize;
        if can_descend && metadata.is_dir() {
            if let Ok(entries) = std::fs::read_dir(path) {
                for entry in entries.flatten() {
                    if waiting + children.len() >= 4096 {
                        return Err(ioe(vm, "file walk entry limit"));
                    }
                    let path = entry.path();
                    path_bytes += path.capacity() + 2 * std::mem::size_of::<(PathBuf, usize)>();
                    vm.execution
                        .check_allocation(path_bytes)
                        .map_err(nat_fatal)?;
                    children.push((path, level + 1));
                }
            }
        }
        require_payload!(mut vm, iterator => Native::FileTreeIterator { pending, next, .. });
        pending.extend(children.into_iter().rev());
        *next = Some(text);
        vm.arena.update_payload_size(iterator.as_obj());
        return Ok(JValue::Int(1));
    }
}

fn next(vm: &mut Vm, args: &[JValue]) -> R {
    if has_next(vm, args)?.is_zero() {
        return Err(no_such_elem(vm));
    }
    require_payload!(mut vm, args[0] => Native::FileTreeIterator { next, .. });
    let Some(path) = next.take() else {
        return Err(no_such_elem(vm));
    };
    vm.arena.update_payload_size(args[0].as_obj());
    alloc(vm, "Ljava/io/File;", Native::File { path })
}

pub(crate) const TABLE: &[NativeEntry] = binding_table! {
    ["Lkotlin/io/FilesKt;"] static "walkTopDown" "(Ljava/io/File;)Lkotlin/io/FileTreeWalk;" => walk;
    [WALK]
        instance "maxDepth" "(I)Lkotlin/io/FileTreeWalk;" => max_depth;
        instance "iterator" "()Ljava/util/Iterator;" => iterator;
    [ITERATOR]
        instance "hasNext" "()Z" => has_next;
        instance "next" ["()Ljava/io/File;", "()Ljava/lang/Object;"] => next;
};

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn walk_yields_the_directory_before_children_and_respects_depth() {
        let mut context =
            crate::Context::new_with(&crate::test_fixture(), Default::default()).unwrap();
        let root = context.vm().cache_root_path().to_owned();
        context.set_private_files_directory(&root).unwrap();
        let subdirectory = format!("{root}/subdirectory");
        std::fs::create_dir_all(&subdirectory).unwrap();
        std::fs::write(format!("{subdirectory}/leaf"), []).unwrap();
        let vm = context.vm();
        let file = alloc(vm, "Ljava/io/File;", Native::File { path: root.clone() }).unwrap();
        let walk = walk(vm, &[file]).unwrap();
        let shallow = max_depth(vm, &[walk, JValue::Int(1)]).unwrap();
        let sequence = iterator(vm, &[shallow]).unwrap();
        for expected in [&root, &subdirectory] {
            let file = next(vm, &[sequence]).unwrap();
            assert!(matches!(payload(vm, file), Some(Native::File { path }) if path == expected));
        }
        assert_eq!(has_next(vm, &[sequence]).unwrap(), JValue::Int(0));
        assert!(next(vm, &[sequence]).is_err());
        std::fs::remove_dir_all(root).unwrap();
    }
}
