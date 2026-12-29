//! A closed set of imports for Rust std. No WASI context, environment,
//! inherited descriptors, preopened directories, sockets or native code.
use super::{Command, MAX_FRAME};
use crate::Error;
use ring::rand::{SecureRandom, SystemRandom};
use serde::de::DeserializeOwned;
use std::io::Cursor;
use std::time::{Duration, Instant, SystemTime};
use wasmi::{
    Caller, CompilationMode, Config, Engine, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, TypedFunc,
};

const WASI: &str = "wasi_snapshot_preview1";
const FUEL: u64 = 100_000_000;
const BAD_FD: u32 = 8;
const FAULT: u32 = 21;
const INVALID: u32 = 28;

struct State {
    limits: StoreLimits,
    origin: Instant,
    random_left: usize,
}

type Host<'a> = Caller<'a, State>;

fn write(caller: &mut Host<'_>, address: u32, bytes: &[u8]) -> u32 {
    if let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory())
        && memory.write(caller, address as usize, bytes).is_ok()
    {
        return 0;
    }
    FAULT
}

fn sizes(mut caller: Host<'_>, count: u32, bytes: u32) -> u32 {
    write(&mut caller, count, &[0; 4]) | write(&mut caller, bytes, &[0; 4])
}

fn clock(mut caller: Host<'_>, id: u32, _: u64, out: u32) -> u32 {
    let time = match id {
        0 => SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap_or_default(),
        1 => caller.data().origin.elapsed() + Duration::from_secs(1),
        _ => return INVALID,
    };
    write(&mut caller, out, &(time.as_nanos() as u64).to_le_bytes())
}

fn random(mut caller: Host<'_>, start: u32, len: u32) -> u32 {
    let Some(left) = caller.data().random_left.checked_sub(len as usize) else {
        return INVALID;
    };
    caller.data_mut().random_left = left;
    if let Some(memory) = caller.get_export("memory").and_then(|e| e.into_memory())
        && let Some(data) = memory.data_mut(&mut caller).get_mut(start as usize..)
        && let Some(data) = data.get_mut(..len as usize)
        && SystemRandom::new().fill(data).is_ok()
    {
        return 0;
    }
    FAULT
}

fn imports(engine: &Engine) -> Result<Linker<State>, wasmi::errors::LinkerError> {
    let mut linker = Linker::new(engine);
    linker.func_wrap(WASI, "clock_time_get", clock)?;
    linker.func_wrap(WASI, "random_get", random)?;
    for (count, read) in [
        ("environ_sizes_get", "environ_get"),
        ("args_sizes_get", "args_get"),
    ] {
        linker.func_wrap(WASI, count, sizes)?;
        linker.func_wrap(WASI, read, |_: u32, _: u32| 0u32)?;
    }
    // Rust std links these even for an application with no file I/O. Report
    // "bad descriptor", including for stdout and for libc's preopen probe.
    linker.func_wrap(WASI, "fd_close", |_: u32| BAD_FD)?;
    for name in ["fd_fdstat_get", "fd_prestat_get", "fd_filestat_get"] {
        linker.func_wrap(WASI, name, |_: u32, _: u32| BAD_FD)?;
    }
    linker.func_wrap(WASI, "fd_prestat_dir_name", |_: u32, _: u32, _: u32| BAD_FD)?;
    for name in ["fd_read", "fd_write"] {
        linker.func_wrap(WASI, name, |_: u32, _: u32, _: u32, _: u32| BAD_FD)?;
    }
    linker.func_wrap(WASI, "fd_seek", |_: u32, _: u64, _: u32, _: u32| BAD_FD)?;
    linker.func_wrap(
        WASI,
        "path_open",
        |_: u32, _: u32, _: u32, _: u32, _: u32, _: u64, _: u64, _: u32, _: u32| BAD_FD,
    )?;
    linker.func_wrap(WASI, "proc_exit", |code: i32| -> Result<(), wasmi::Error> {
        Err(wasmi::Error::i32_exit(code))
    })?;
    Ok(linker)
}

pub(super) struct Instance {
    store: Store<State>,
    memory: Memory,
    input: TypedFunc<u32, u32>,
    call: TypedFunc<(), u64>,
    buffer: Vec<u8>,
}

impl Instance {
    pub fn load(wasm: &[u8]) -> Result<Self, Error> {
        let mut config = Config::default();
        config
            .compilation_mode(CompilationMode::LazyTranslation)
            .allow_start_fn(false)
            .consume_fuel(true)
            .set_max_recursion_depth(512);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm).map_err(|_| Error::Module)?;
        let limits = StoreLimitsBuilder::new()
            .instances(1)
            .memories(1)
            .memory_size(64 * 1024 * 1024)
            .tables(1)
            .table_elements(32_768)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(
            &engine,
            State {
                origin: Instant::now(),
                limits,
                random_left: 65_536,
            },
        );
        store.limiter(|state| &mut state.limits);
        store.set_fuel(FUEL).map_err(|_| Error::Module)?;
        let instance = imports(&engine)
            .map_err(|_| Error::Module)?
            .instantiate_and_start(&mut store, &module)
            .map_err(|_| Error::Module)?;
        let input = instance
            .get_typed_func(&store, "prism_app_input_v1")
            .map_err(|_| Error::Module)?;
        let call = instance
            .get_typed_func(&store, "prism_app_call_v1")
            .map_err(|_| Error::Module)?;
        let memory = instance.get_memory(&store, "memory").ok_or(Error::Module)?;
        let start = instance
            .get_typed_func::<(), ()>(&store, "_start")
            .map_err(|_| Error::Module)?;
        // Run the same main() used by the desktop binary. Application::run
        // registers its initializer. No host effects can be issued here.
        start.call(&mut store, ()).map_err(|_| Error::Execution)?;
        Ok(Self {
            store,
            memory,
            input,
            call,
            buffer: vec![0; MAX_FRAME],
        })
    }

    pub fn send<T: DeserializeOwned>(&mut self, command: Command) -> Result<T, Error> {
        let mut cursor = Cursor::new(self.buffer.as_mut_slice());
        serde_json::to_writer(&mut cursor, &command).map_err(|_| Error::Input)?;
        let len = cursor.position() as usize;
        let store = &mut self.store;
        store.data_mut().random_left = 65_536;
        store.set_fuel(FUEL).map_err(|_| Error::Execution)?;
        let ptr = self
            .input
            .call(&mut *store, len as u32)
            .map_err(|_| Error::Execution)?;
        self.memory
            .write(&mut *store, ptr as usize, &self.buffer[..len])
            .map_err(|_| Error::Execution)?;
        let range = self
            .call
            .call(&mut *store, ())
            .map_err(|_| Error::Execution)?;
        let start = range as u32 as usize;
        let len = (range >> 32) as usize;
        if !(1..=MAX_FRAME).contains(&len) {
            return Err(Error::Execution);
        }
        let end = start.checked_add(len).ok_or(Error::Execution)?;
        let bytes = self
            .memory
            .data(&*store)
            .get(start..end)
            .ok_or(Error::Execution)?;
        serde_json::from_slice(bytes).map_err(|_| Error::Execution)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use prism_core::update::{Answer, Query};

    fn app(imports: &str, body: &str) -> Vec<u8> {
        wat::parse_str(format!(
            r#"(module {imports}
            (memory (export "memory") 1)
            (func (export "_start"))
            (func (export "prism_app_input_v1") (param i32) (result i32) i32.const 16)
            (func (export "prism_app_call_v1") (result i64) {body})
        )"#
        ))
        .unwrap()
    }

    #[test]
    fn restrict_imports_and_memory_and_bound_each_returned_frame() {
        for import in [
            r#"(import "env" "unavailable" (func))"#,
            r#"(import "wasi_snapshot_preview1" "sock_accept" (func))"#,
        ] {
            assert!(matches!(
                Instance::load(&app(import, "i64.const 0")),
                Err(Error::Module)
            ));
        }
        let oversized = wat::parse_str("(module (memory (export \"memory\") 2048))").unwrap();
        assert!(matches!(Instance::load(&oversized), Err(Error::Module)));
        for body in [
            "i64.const 0",
            "i64.const -1",
            "i64.const 12884967423",
            "unreachable",
        ] {
            let mut vm = Instance::load(&app("", body)).unwrap();
            let reply = vm.send::<Answer>(Command::Query(Query::Named("x".into())));
            assert!(matches!(reply, Err(Error::Execution)));
        }
    }
}
