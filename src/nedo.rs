//! One NeDO CUDA worker per FormFrame daemon. All physical state crosses the
//! bridge explicitly, so concurrent jobs never advance one another's garments.
use crate::{R, V, fail, system};
use std::{
    io::{Read, Write},
    path::PathBuf,
    process::{Child, Stdio},
    sync::{Arc, Mutex, mpsc},
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct Cloth {
    mesh: Arc<Vec<u8>>,
    mesh_hash: String,
    body_min: usize,
    positions: Vec<V>,
    velocities: Vec<V>,
    previous_body: Vec<V>,
    initialized: bool,
}

fn encode(data: &mut Vec<u8>, points: &[V]) -> R<()> {
    for p in points {
        for x in p.a() {
            if !(x as f32).is_finite() {
                return fail("NeDO requires finite float32 coordinates");
            }
            data.extend_from_slice(&(x as f32).to_le_bytes());
        }
    }
    Ok(())
}

impl Cloth {
    pub fn new(
        rest: Vec<V>,
        faces: Vec<[u32; 3]>,
        pins: Vec<bool>,
        body_faces: Vec<[u32; 3]>,
        sheet_density: Option<f64>,
    ) -> R<Self> {
        if rest.is_empty()
            || faces.is_empty()
            || rest.len() != pins.len()
            || faces.iter().flatten().any(|&i| i as usize >= rest.len())
        {
            return fail("NeDO needs a triangular cloth mesh with a pin mask per vertex");
        }
        if sheet_density.is_some_and(|d| !d.is_finite() || d <= 0.) {
            return fail("NeDO sheet density must be positive and finite");
        }
        let mut mesh = Vec::new();
        for n in [rest.len(), faces.len(), body_faces.len()] {
            mesh.extend_from_slice(&u32::try_from(n)?.to_le_bytes());
        }
        // Zero selects the upstream garment material. Terra supplies kg/m².
        mesh.extend_from_slice(&sheet_density.unwrap_or(0.).to_le_bytes());
        encode(&mut mesh, &rest)?;
        for &i in faces.iter().chain(&body_faces).flatten() {
            mesh.extend_from_slice(&i.to_le_bytes());
        }
        mesh.extend(pins.into_iter().map(u8::from));
        let mut hash = crate::batch::sha256::Hash::new()?;
        hash.add_source(&[&mesh])?;
        Ok(Self {
            mesh_hash: hash.finish()?,
            mesh: Arc::new(mesh),
            body_min: body_faces
                .iter()
                .flatten()
                .max()
                .map_or(0, |&i| i as usize + 1),
            velocities: vec![V::default(); rest.len()],
            positions: rest,
            previous_body: Vec::new(),
            initialized: false,
        })
    }
    pub fn positions(&self) -> &[V] {
        &self.positions
    }
    pub fn velocities(&self) -> &[V] {
        &self.velocities
    }
    pub fn heap_bytes(&self) -> usize {
        self.mesh.capacity()
            + self.mesh_hash.capacity()
            + (self.positions.capacity()
                + self.velocities.capacity()
                + self.previous_body.capacity())
                * size_of::<V>()
    }
    pub fn set_state(&mut self, positions: &[V], velocities: &[V]) -> R<()> {
        if positions.len() != self.positions.len()
            || velocities.len() != positions.len()
            || positions
                .iter()
                .chain(velocities)
                .any(|p| !p.len().is_finite())
        {
            return fail("invalid NeDO cloth state");
        }
        self.positions.copy_from_slice(positions);
        self.velocities.copy_from_slice(velocities);
        self.initialized = true;
        Ok(())
    }
    // Match the 3 m per tick cut guard used by Physics::integrate. A cut
    // starts from the new skin, with no velocity or swept body from the old shot.
    pub(crate) fn reset_on_cut(&mut self, deltas: &[V], body: &[V]) -> bool {
        let cut = deltas.iter().any(|d| d.len() > 3.)
            || body
                .iter()
                .zip(&self.previous_body)
                .any(|(&a, &b)| (a - b).len() > 3.);
        if cut {
            self.initialized = false;
            self.velocities.fill(V::default());
            self.previous_body.clear();
        }
        cut
    }
    pub fn step(
        &mut self,
        targets: &[V],
        body: &[V],
        accelerations: &[V],
        dt: f64,
        gravity: f64,
    ) -> R<()> {
        system::check_canceled()?;
        let n = self.positions.len();
        if targets.len() != n
            || body.len() < self.body_min
            || (!accelerations.is_empty() && accelerations.len() != n)
            || !(dt > 0. && dt <= 1.)
            || !(gravity as f32).is_finite()
        {
            return fail("invalid NeDO time step, gravity or mesh dimensions");
        }
        let mut request = Vec::with_capacity(20 + n * 36 + body.len() * 24);
        request.extend_from_slice(&u32::try_from(body.len())?.to_le_bytes());
        request.extend_from_slice(&dt.to_le_bytes());
        request.extend_from_slice(&gravity.to_le_bytes());
        encode(
            &mut request,
            if self.initialized {
                &self.positions
            } else {
                targets
            },
        )?;
        if accelerations.is_empty() {
            encode(&mut request, &self.velocities)?;
        } else {
            for (v, a) in self.velocities.iter().zip(accelerations) {
                encode(&mut request, &[*v + *a * dt])?;
            }
        }
        encode(&mut request, targets)?;
        encode(
            &mut request,
            if self.previous_body.len() == body.len() {
                &self.previous_body
            } else {
                body
            },
        )?;
        encode(&mut request, body)?;
        let mut h = crate::batch::sha256::Hash::new()?;
        h.add_source(&[self.mesh_hash.as_bytes()])?;
        h.add_source(&[&request])?;
        // A result holds one 120 Hz tick. A 32-entry LRU would miss every
        // tick on replay of even a one-second clip. The byte budget still applies.
        static CACHE: crate::bake_cache::BakeCache<String, Vec<u8>> =
            crate::bake_cache::BakeCache::new();
        let (bytes, hit) = CACHE.get_or_bake(
            h.finish()?,
            system::cache_budget().shared,
            || solve(self.mesh.clone(), request, 24 * n),
            |key, b| key.capacity() + b.capacity(),
        )?;
        let floats = |b: &[u8]| f32::from_le_bytes(b.try_into().unwrap()) as f64;
        #[allow(clippy::chunks_exact_to_as_chunks)]
        for (v, b) in self
            .positions
            .iter_mut()
            .chain(&mut self.velocities)
            .zip(bytes.chunks_exact(12))
        {
            *v = V(floats(&b[..4]), floats(&b[4..8]), floats(&b[8..]));
        }
        self.previous_body.clear();
        self.previous_body.extend_from_slice(body);
        self.initialized = true;
        system::cache_event(if hit { "nedo_hit" } else { "nedo_step" });
        Ok(())
    }
}

const NEDO_HINT: &str = "Set FORMFRAME_NEDO_HOME to a compatible nedo/ and nedo-env/ installation with checkpoints/2026-12-05.pt. See docs/CLI.md.";

fn home() -> R<PathBuf> {
    if let Some(path) = std::env::var_os("FORMFRAME_NEDO_HOME") {
        if path.is_empty() {
            return fail("FORMFRAME_NEDO_HOME is empty");
        }
        return Ok(path.into());
    }
    let path = std::env::var_os(crate::pal::sidecar::HOME_ENV)
        .map(PathBuf::from)
        .and_then(|p| std::fs::read_to_string(p.join(".formframe/nedo-home.txt")).ok());
    match path {
        Some(p) if !p.trim().is_empty() => Ok(PathBuf::from(p.trim())),
        _ => fail(
            "NeDO cloth requires FORMFRAME_NEDO_HOME with nedo/ and nedo-env/; see docs/CLI.md",
        ),
    }
}
struct Request {
    mesh: Arc<Vec<u8>>,
    data: Vec<u8>,
    expected: usize,
    reply: mpsc::Sender<R<Vec<u8>>>,
}
struct Worker {
    child: Child,
    requests: mpsc::Sender<Request>,
}
impl Drop for Worker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}
impl Worker {
    fn start() -> R<Self> {
        let home = home()?.canonicalize()?;
        let python = home.join(crate::pal::sidecar::NEDO_PYTHON);
        let root = home.join("nedo");
        if !python.is_file() || !root.join("checkpoints/2026-12-05.pt").is_file() {
            return fail("NeDO runtime or checkpoint missing; check FORMFRAME_NEDO_HOME");
        }
        let mut cmd = crate::pal::sidecar::background(&python);
        let code = concat!(
            include_str!("../tools/nedo_solver.py"),
            "\n",
            include_str!("../tools/nedo_worker.py")
        );
        // Native CUDA packages can write to fd 1 before our first request.
        const BOOT: &str = "import os,sys\noutput=os.fdopen(os.dup(1),'wb')\nos.dup2(2,1)\nexec(sys.stdin.buffer.read(int(sys.argv[1])))";
        let mut child = cmd
            .args(["-I", "-u", "-c", BOOT])
            .arg(code.len().to_string())
            .arg(root)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        let mut tx = child.stdin.take().unwrap();
        let mut rx = child.stdout.take().unwrap();
        let (requests, queue) = mpsc::channel::<Request>();
        let worker = Self { child, requests };
        std::thread::Builder::new()
            .name("nedo-io".into())
            .spawn(move || {
                if tx.write_all(code.as_bytes()).is_err() {
                    return;
                }
                let mut previous: Option<Arc<Vec<u8>>> = None;
                for job in queue {
                    let result = (|| -> R<Vec<u8>> {
                        let mesh = if previous
                            .as_ref()
                            .is_some_and(|p| Arc::ptr_eq(p, &job.mesh) || p == &job.mesh)
                        {
                            &[][..]
                        } else {
                            job.mesh.as_slice()
                        };
                        tx.write_all(&u32::try_from(mesh.len())?.to_le_bytes())?;
                        tx.write_all(&u32::try_from(job.data.len())?.to_le_bytes())?;
                        tx.write_all(mesh)?;
                        tx.write_all(&job.data)?;
                        tx.flush()?;
                        let mut len = [0; 4];
                        rx.read_exact(&mut len)?;
                        let err = u32::from_le_bytes(len) as usize;
                        if err > 0 {
                            let mut reason = vec![0; err.min(8192)];
                            rx.read_exact(&mut reason)?;
                            return fail(&format!("NeDO: {}", String::from_utf8_lossy(&reason)));
                        }
                        let mut out = vec![0; job.expected];
                        rx.read_exact(&mut out)?;
                        #[allow(clippy::chunks_exact_to_as_chunks)]
                        if out
                            .chunks_exact(4)
                            .any(|b| !f32::from_le_bytes(b.try_into().unwrap()).is_finite())
                        {
                            return fail("nonfinite NeDO state");
                        }
                        Ok(out)
                    })();
                    let failed = result.is_err();
                    let _ = job.reply.send(result);
                    if failed {
                        break;
                    }
                    previous = Some(job.mesh);
                }
            })?;
        Ok(worker)
    }
}

fn solve(mesh: Arc<Vec<u8>>, data: Vec<u8>, expected: usize) -> R<Vec<u8>> {
    // ponytail: serialize GPU misses to keep one CUDA context and model; batch if queue latency dominates.
    static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
    let mut slot = loop {
        match WORKER.try_lock() {
            Ok(lock) => break lock,
            Err(std::sync::TryLockError::Poisoned(p)) => break p.into_inner(),
            Err(std::sync::TryLockError::WouldBlock) => {
                system::check_canceled()?;
                std::thread::sleep(Duration::from_millis(5));
            }
        }
    };
    system::check_canceled()?;
    if slot.is_none() {
        *slot = Some(match Worker::start() {
            Ok(worker) => worker,
            Err(e) => return crate::fail_hint(format!("NeDO startup failed: {e}"), NEDO_HINT),
        });
    }
    let (reply, result) = mpsc::channel();
    let run = (|| {
        slot.as_ref()
            .unwrap()
            .requests
            .send(Request {
                mesh,
                data,
                expected,
                reply,
            })
            .map_err(|_| "NeDO worker exited")?;
        let start = Instant::now();
        loop {
            match result.recv_timeout(Duration::from_millis(100)) {
                Ok(r) => return r,
                Err(mpsc::RecvTimeoutError::Timeout)
                    if start.elapsed() < Duration::from_secs(240) =>
                {
                    system::check_canceled()?
                }
                _ => return fail("NeDO worker disconnected or timed out"),
            }
        }
    })();
    match run {
        Ok(bytes) => Ok(bytes),
        Err(e) => {
            *slot = None;
            system::check_canceled()?;
            crate::fail_hint(e.to_string(), NEDO_HINT)
        }
    }
}

#[test]
fn cloth_cut_discards_velocity_and_swept_body() {
    let zero = V::default();
    let edge = V(3., 0., 0.);
    let jump = V(4., 0., 0.);
    let mut c = Cloth::new(
        vec![zero, edge, V(0., 1., 0.)],
        vec![[0, 1, 2]],
        vec![true, false, false],
        vec![],
        None,
    )
    .unwrap();
    for (delta, body) in [(jump, zero), (zero, jump)] {
        c.set_state(&[zero; 3], &[edge; 3]).unwrap();
        c.previous_body.push(zero);
        assert!(!c.reset_on_cut(&[edge; 3], &[edge]));
        assert!(c.initialized && c.velocities[0].len() == 3.);
        assert!(c.reset_on_cut(&[delta; 3], &[body]));
        assert!(!c.initialized && c.previous_body.is_empty());
        assert!(c.velocities.iter().all(|v| v.len() == 0.));
    }
}
