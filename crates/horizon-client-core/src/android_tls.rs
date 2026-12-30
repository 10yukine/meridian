//! Bionic has a process-wide limit of 128 pthread keys. On Android, Rust
//! std allocates an OS key for each touched thread-local declaration. Entering a
//! world touches far more client keys than the launcher. Use one std key across
//! the client crates, retaining per-thread values and std's thread-exit cleanup.
//! Desktop continues to use std's original keys.
use std::{
    any::Any,
    cell::{Cell, RefCell},
    fmt,
    rc::Rc,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

#[derive(Default)]
enum Slot {
    #[default]
    Empty,
    Initializing,
    Ready(Rc<dyn Any>),
}

type Slots = RefCell<Vec<Slot>>;

// std marks SLOTS inaccessible before running the slot destructors. A destructor
// can use try_with to detect shutdown, but must never create a new store here.
std::thread_local! {
    static SLOTS: Slots = const { RefCell::new(Vec::new()) };
}

static NEXT: AtomicUsize = AtomicUsize::new(0);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccessError;

impl fmt::Display for AccessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("client thread-local storage is being destroyed")
    }
}

impl std::error::Error for AccessError {}

/// One logical key. Only the index and initializer are shared across threads.
pub struct LocalKey<T: 'static> {
    index: OnceLock<usize>,
    init: fn() -> T,
}

struct Initialization<'a> {
    slots: &'a Slots,
    index: usize,
}

impl Drop for Initialization<'_> {
    fn drop(&mut self) {
        let mut slots = self.slots.borrow_mut();
        if matches!(slots[self.index], Slot::Initializing) {
            // An unwinding initializer may be tried again on this thread.
            slots[self.index] = Slot::Empty;
        }
    }
}

impl<T: 'static> LocalKey<T> {
    pub const fn new(init: fn() -> T) -> Self {
        Self {
            index: OnceLock::new(),
            init,
        }
    }

    fn try_access<R>(
        &'static self,
        mut explicit: Option<T>,
        f: impl FnOnce(&T, Option<T>) -> R,
    ) -> Result<R, AccessError> {
        SLOTS
            .try_with(|slots| {
                let index = *self
                    .index
                    .get_or_init(|| NEXT.fetch_add(1, Ordering::Relaxed));
                let cached = {
                    let mut slots = slots.borrow_mut();
                    if index >= slots.len() {
                        slots.resize_with(index + 1, Slot::default);
                    }
                    match &slots[index] {
                        Slot::Ready(value) => Ok(Some(Rc::clone(value))),
                        Slot::Initializing => Err(()),
                        Slot::Empty => {
                            slots[index] = Slot::Initializing;
                            Ok(None)
                        }
                    }
                };
                let value = cached
                    .expect("recursive client thread-local initialization")
                    .unwrap_or_else(|| {
                        let _init = Initialization { slots, index };
                        let value: Rc<dyn Any> = Rc::new(explicit.take().unwrap_or_else(self.init));
                        slots.borrow_mut()[index] = Slot::Ready(Rc::clone(&value));
                        value
                    });

                // Initializers and callbacks can access other keys, which can
                // grow the vector. Do not hold its borrow across user code.
                let value = value.downcast_ref::<T>().expect("unique client TLS slot");
                f(value, explicit)
            })
            .map_err(|_| AccessError)
    }

    pub fn try_with<R>(&'static self, f: impl FnOnce(&T) -> R) -> Result<R, AccessError> {
        self.try_access(None, |value, _| f(value))
    }

    pub fn with<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        self.try_with(f).expect("client thread-local access")
    }
}

impl<T: 'static> LocalKey<Cell<T>> {
    pub fn get(&'static self) -> T
    where
        T: Copy,
    {
        self.with(Cell::get)
    }

    pub fn set(&'static self, value: T) {
        self.try_access(Some(Cell::new(value)), |cell, explicit| {
            if let Some(new) = explicit {
                cell.set(new.into_inner());
            }
        })
        .expect("client thread-local access");
    }

    pub fn replace(&'static self, value: T) -> T {
        self.with(|cell| cell.replace(value))
    }

    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(Cell::take)
    }
}

impl<T: 'static> LocalKey<RefCell<T>> {
    pub fn set(&'static self, value: T) {
        self.try_access(Some(RefCell::new(value)), |cell, explicit| {
            if let Some(new) = explicit {
                drop(cell.replace(new.into_inner()));
            }
        })
        .expect("client thread-local access");
    }

    pub fn replace(&'static self, value: T) -> T {
        self.with(|cell| cell.replace(value))
    }

    pub fn take(&'static self) -> T
    where
        T: Default,
    {
        self.with(RefCell::take)
    }

    pub fn with_borrow<R>(&'static self, f: impl FnOnce(&T) -> R) -> R {
        self.with(|cell| f(&cell.borrow()))
    }

    pub fn with_borrow_mut<R>(&'static self, f: impl FnOnce(&mut T) -> R) -> R {
        self.with(|cell| f(&mut cell.borrow_mut()))
    }
}

#[doc(hidden)]
#[macro_export]
macro_rules! android_thread_local {
    ($($(#[$attr:meta])* $vis:vis static $name:ident: $ty:ty = $init:expr);+ $(;)?) => {$(
        $(#[$attr])*
        $vis static $name: $crate::android_tls::LocalKey<$ty> =
            $crate::android_tls::LocalKey::new(|| $init);
    )+};
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{panic, thread};

    crate::android_thread_local! {
        static WORDS: RefCell<Vec<&'static str>> = const { RefCell::new(Vec::new()) };
        static NUMBER: Cell<u32> = const { Cell::new(17) };
        static RECURSIVE: Cell<u32> = {
            if NUMBER.get() == 17 {
                RECURSIVE.get();
            }
            Cell::new(42)
        };
        static NESTED: Cell<u32> = Cell::new(NUMBER.get() * 2);
        static EXPLICIT_CELL: Cell<u32> = panic!("set unexpectedly ran lazy initializer");
        static EXPLICIT_REFCELL: RefCell<String> = panic!("set unexpectedly ran lazy initializer");
        static FOR_DROP: Cell<u32> = Cell::new(0);
        static NOT_YET_CREATED: Cell<u32> = panic!("destroyed TLS was resurrected");
        static DROP_PROBE: DropProbe = DropProbe;
    }

    static DROPPED: AtomicUsize = AtomicUsize::new(0);

    struct DropProbe;

    impl Drop for DropProbe {
        fn drop(&mut self) {
            assert_eq!(FOR_DROP.try_with(Cell::get), Err(AccessError));
            assert_eq!(NOT_YET_CREATED.try_with(Cell::get), Err(AccessError));
            DROPPED.fetch_add(1, Ordering::Relaxed);
        }
    }

    #[test]
    fn threads_do_not_share_values() {
        NUMBER.set(25);
        WORDS.set(vec!["outer"]);
        let other = thread::spawn(|| {
            assert_eq!(NUMBER.get(), 17);
            WORDS.with_borrow_mut(|s| s.push("worker"));
            NUMBER.set(31);
            WORDS.take()
        });
        assert_eq!(other.join().unwrap(), ["worker"]);
        assert_eq!(NUMBER.take(), 25);
        assert_eq!(WORDS.take(), ["outer"]);
    }

    #[test]
    fn lazy_and_explicit_initialization_can_mix() {
        EXPLICIT_CELL.set(13);
        assert_eq!(EXPLICIT_CELL.replace(16), 13);
        EXPLICIT_REFCELL.set("supplied".into());
        assert_eq!(EXPLICIT_REFCELL.replace("second".into()), "supplied");
        assert_eq!(EXPLICIT_REFCELL.take(), "second");
        assert_eq!(NUMBER.replace(25), 17);
        assert_eq!(NESTED.get(), 50);
    }

    #[test]
    fn callbacks_may_initialize_other_keys_while_holding_a_borrow() {
        WORDS.with_borrow_mut(|words| {
            words.push("first");
            assert_eq!(NESTED.get(), 34);
            NUMBER.set(99);
            words.push("second");
        });
        assert_eq!(WORDS.with_borrow(Vec::len), 2);
        assert_eq!(NUMBER.get(), 99);
    }

    #[test]
    fn recursive_initializer_unwinds_and_can_be_retried() {
        assert!(panic::catch_unwind(|| RECURSIVE.get()).is_err());
        NUMBER.set(5);
        assert_eq!(RECURSIVE.get(), 42);
    }

    #[test]
    fn thread_teardown_drops_once_without_reopening_other_slots() {
        thread::spawn(|| {
            FOR_DROP.set(7);
            DROP_PROBE.with(|_| {});
        })
        .join()
        .unwrap();
        assert_eq!(DROPPED.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn hundreds_of_logical_keys_use_the_same_thread_store() {
        let keys: Vec<&'static LocalKey<Cell<usize>>> = (0..256)
            .map(|_| &*Box::leak(Box::new(LocalKey::new(|| Cell::new(0)))))
            .collect();
        for (i, key) in keys.iter().enumerate() {
            key.set(i);
        }
        for (i, key) in keys.iter().enumerate().rev() {
            assert_eq!(key.get(), i);
        }
    }
}
