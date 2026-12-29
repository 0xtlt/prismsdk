use crate::{Error, MAX_MESSAGE};
use serde::{Serialize, de::DeserializeOwned};
use std::io::Cursor;
use wasmi::{
    CompilationMode, Config, EnforcedLimits, Engine, Linker, Memory, Module, Store, StoreLimits,
    StoreLimitsBuilder, TypedFunc,
};

// One instance per prepared update. No imports, WASI, start function or JIT.
// Fuel is shared by the two calls making up a message.
const FUEL: u64 = 2_000_000;

pub(crate) struct Vm {
    pub module: Module,
    store: Store<StoreLimits>,
    memory: Memory,
    input: TypedFunc<(), u32>,
    call: TypedFunc<u32, u64>,
    buffer: Vec<u8>,
}

impl Vm {
    pub fn load(wasm: &[u8]) -> Result<Self, Error> {
        if !wasm.starts_with(b"\0asm\x01\0\0\0") {
            return Err(Error::Module);
        }
        let mut config = Config::default();
        config
            .compilation_mode(CompilationMode::Eager)
            .enforced_limits(EnforcedLimits::strict())
            .allow_start_fn(false)
            .consume_fuel(true)
            .set_max_recursion_depth(256);
        let engine = Engine::new(&config);
        let module = Module::new(&engine, wasm).map_err(|_| Error::Module)?;
        Self::instantiate(module)
    }

    pub fn instantiate(module: Module) -> Result<Self, Error> {
        let engine = module.engine();
        let limits = StoreLimitsBuilder::new()
            .instances(1)
            .memories(1)
            .memory_size(8 * 1024 * 1024)
            .tables(1)
            .table_elements(4096)
            .trap_on_grow_failure(true)
            .build();
        let mut store = Store::new(engine, limits);
        store.limiter(|s| s);
        store.set_fuel(FUEL).map_err(|_| Error::Module)?;
        let instance = Linker::new(engine)
            .instantiate_and_start(&mut store, &module)
            .map_err(|_| Error::Module)?;
        let memory = instance.get_memory(&store, "memory").ok_or(Error::Module)?;
        let input = instance
            .get_typed_func(&store, "prism_ota_input_v1")
            .map_err(|_| Error::Module)?;
        let call = instance
            .get_typed_func(&store, "prism_ota_call_v1")
            .map_err(|_| Error::Module)?;
        Ok(Self {
            module,
            store,
            memory,
            input,
            call,
            buffer: vec![0; MAX_MESSAGE],
        })
    }

    pub fn dispatch<R: DeserializeOwned>(&mut self, message: &impl Serialize) -> Result<R, Error> {
        let mut dst = Cursor::new(self.buffer.as_mut_slice());
        serde_json::to_writer(&mut dst, message).map_err(|_| Error::Input)?;
        let len = dst.position() as usize;
        let input = &self.buffer[..len];
        let store = &mut self.store;
        store.set_fuel(FUEL).map_err(|_| Error::Execution)?;
        let ptr = self
            .input
            .call(&mut *store, ())
            .map_err(|_| Error::Execution)?;
        self.memory
            .write(&mut *store, ptr as usize, input)
            .map_err(|_| Error::Execution)?;
        let range = self
            .call
            .call(&mut *store, input.len() as u32)
            .map_err(|_| Error::Execution)?;
        let start = range as u32 as usize;
        let len = (range >> 32) as usize;
        if !(1..=MAX_MESSAGE).contains(&len) {
            return Err(Error::Execution);
        }
        let end = start.checked_add(len).ok_or(Error::Execution)?;
        let result = self
            .memory
            .data(&*store)
            .get(start..end)
            .ok_or(Error::Execution)?;
        serde_json::from_slice(result).map_err(|_| Error::Execution)
    }
}
