//! The proof asked of wgpu before it may draw the desktop (DISP-5), on the
//! real cards of this machine: GLES plays the client and reads the result.
//!
//! 1. a client's buffer is read, and a buffer drawn that others read;
//! 2. the kernel makes a screen image of that buffer;
//! 3. the card waits for the client by itself, and says when it is done.

use std::os::fd::OwnedFd;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use kinesis_gpu::{Carte, Emprunt, Partagee, format_of, wgpu};
use rustix::event::{PollFd, PollFlags, Timespec, poll};
use smithay::backend::allocator::dmabuf::{Dmabuf, DmabufFlags};
use smithay::backend::allocator::{Buffer as _, Format, Fourcc, Modifier};
use smithay::backend::drm::{DrmDeviceFd, DrmNode};
use smithay::backend::egl::EGLDevice;
use smithay::backend::renderer::gles::GlesRenderer;
use smithay::backend::renderer::{Bind, Color32F, ExportMem, Frame, Renderer};
use smithay::reexports::drm::control::{Device as _, PlaneType, plane};
use smithay::reexports::drm::{ClientCapability, Device as _};
use smithay::utils::{DeviceFd, Rectangle, Transform};

use crate::moteur::gles_on;

const CLIENT: Fourcc = Fourcc::Abgr8888;
const ECRAN: Fourcc = Fourcc::Xrgb8888;

/// Shows a texture over the whole target.
const MONTRER: &str = "
@group(0) @binding(0) var image: texture_2d<f32>;

@vertex
fn coin(@builtin(vertex_index) rang: u32) -> @builtin(position) vec4<f32> {
    return vec4(f32(rang & 1u) * 4.0 - 1.0, f32(rang & 2u) * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn point(@builtin(position) ici: vec4<f32>) -> @location(0) vec4<f32> {
    return textureLoad(image, vec2<i32>(ici.xy), 0);
}
";

/// A card seen by both engines.
struct Banc {
    gles: GlesRenderer,
    carte: Carte,
    noeud: DrmNode,
}

/// Every card both engines open. Software rendering has no buffers to share.
fn bancs() -> Vec<Banc> {
    let cartes = EGLDevice::enumerate().unwrap();
    let bancs: Vec<_> = cartes
        .filter_map(|egl| {
            let chemin: PathBuf = egl.render_device_path().ok()?;
            let noeud = DrmNode::from_path(chemin).ok()?;
            let gles = gles_on(egl).ok()?;
            match Carte::open(Some(noeud)) {
                Ok(carte) => Some(Banc { gles, carte, noeud }),
                Err(erreur) => {
                    println!("{noeud} : {erreur:#}");
                    None
                }
            }
        })
        .collect();
    assert!(!bancs.is_empty(), "aucune carte vue par les deux moteurs");
    bancs
}

impl Banc {
    /// The image of a client, in a layout the card announces: four colors,
    /// one a corner.
    fn client(&mut self, cote: i32) -> (Dmabuf, Option<OwnedFd>) {
        let mut tampon = self.client_buffer(cote);
        let mut cible = self.gles.bind(&mut tampon).unwrap();
        let mut trame = self
            .gles
            .render(&mut cible, (cote, cote).into(), Transform::Normal)
            .unwrap();
        let demi = cote / 2;
        for (rang, couleur) in COULEURS.into_iter().enumerate() {
            let coin = (rang as i32 % 2 * demi, rang as i32 / 2 * demi);
            let zone = Rectangle::new(coin.into(), (demi, demi).into());
            trame.clear(Color32F::from(couleur), &[zone]).unwrap();
        }
        let fin = trame.finish().unwrap();
        drop(cible);
        (tampon, fin.export())
    }

    /// A buffer only its descriptors tie to us, as the one of a client.
    fn client_buffer(&self, cote: i32) -> Dmabuf {
        let cote = cote as u32;
        let rangements = self.layouts(CLIENT);
        let partage = self.carte.create_shared((cote, cote), CLIENT, &rangements);
        partage.unwrap().1
    }

    /// The pixels of a shared buffer, as GLES reads them: red, green, blue.
    fn pixels(&mut self, tampon: &Dmabuf, zone: Rectangle<i32, smithay::utils::Buffer>) -> Vec<u8> {
        let mut tampon = tampon.clone();
        let cible = self.gles.bind(&mut tampon).unwrap();
        let copie = self.gles.copy_framebuffer(&cible, zone, CLIENT).unwrap();
        self.gles.map_texture(&copie).unwrap().to_vec()
    }

    /// The layouts the card draws and GLES reads back.
    fn layouts(&self, format: Fourcc) -> Vec<Modifier> {
        let lus = self.gles.egl_context().dmabuf_render_formats();
        self.carte
            .modifiers(format, true)
            .into_iter()
            .map(|(un, _)| un)
            .filter(|un| lus.iter().any(|lu| lu.code == format && lu.modifier == *un))
            .collect()
    }

    fn show(&self, source: &Partagee, cible: &Partagee) -> wgpu::CommandBuffer {
        let appareil = &self.carte.appareil;
        let module = appareil.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: None,
            source: wgpu::ShaderSource::Wgsl(MONTRER.into()),
        });
        let moule = appareil.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: None,
            layout: None,
            vertex: wgpu::VertexState {
                module: &module,
                entry_point: None,
                compilation_options: Default::default(),
                buffers: &[],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &module,
                entry_point: None,
                compilation_options: Default::default(),
                targets: &[Some(cible.texture.format().into())],
            }),
            multiview_mask: None,
            cache: None,
        });
        let lie = appareil.create_bind_group(&wgpu::BindGroupDescriptor {
            label: None,
            layout: &moule.get_bind_group_layout(0),
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(
                    &source.texture.create_view(&Default::default()),
                ),
            }],
        });
        let vue = cible.texture.create_view(&Default::default());
        let mut encodeur = appareil.create_command_encoder(&Default::default());
        let mut passe = encodeur.begin_render_pass(&wgpu::RenderPassDescriptor {
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &vue,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        passe.set_pipeline(&moule);
        passe.set_bind_group(0, &lie, &[]);
        passe.draw(0..3, 0..1);
        drop(passe);
        encodeur.finish()
    }
}

const COULEURS: [[f32; 4]; 4] = [
    [1.0, 0.0, 0.0, 1.0],
    [0.0, 1.0, 0.0, 1.0],
    [0.0, 0.0, 1.0, 1.0],
    [1.0, 1.0, 0.0, 1.0],
];

/// True when the card is past this fence.
fn passed(barriere: &OwnedFd, patience: Duration) -> bool {
    let mut attente = [PollFd::new(barriere, PollFlags::IN)];
    let patience = Timespec::try_from(patience).unwrap();
    poll(&mut attente, Some(&patience)).unwrap() > 0
}

#[test]
fn a_client_buffer_is_drawn_into_one_that_others_read() {
    for mut banc in bancs() {
        // Taller than the tallest block of a layout (256 rows): the NVIDIA
        // GLES refuses a shared image its blocks overflow.
        let taille = (512, 512);
        let (client, barriere) = banc.client(512);
        let source = banc.carte.import(&client, false).unwrap();
        for format in [CLIENT, Fourcc::Argb8888] {
            // In each layout of its own: one a screen wants may be any.
            for rangement in banc.layouts(format) {
                let (cible, sortie) = banc
                    .carte
                    .create_shared((512, 512), format, &[rangement])
                    .unwrap();
                let apres = barriere.as_ref().map(|un| un.try_clone().unwrap());
                let dessin = banc.show(&source, &cible);
                let emprunts = vec![
                    Emprunt {
                        tampon: &source,
                        apres,
                    },
                    Emprunt {
                        tampon: &cible,
                        apres: None,
                    },
                ];
                let fin = banc.carte.submit(emprunts, [dessin]).unwrap();
                assert!(fin.is_none_or(|fin| passed(&fin, Duration::from_secs(5))));
                let pixels = banc.pixels(&sortie, Rectangle::from_size(taille.into()));
                for (rang, couleur) in COULEURS.into_iter().enumerate() {
                    let (x, y) = (128 + rang % 2 * 256, 128 + rang / 2 * 256);
                    let lu = &pixels[(y * 512 + x) * 4..][..4];
                    let voulu = couleur.map(|un| (un * 255.0) as u8);
                    assert_eq!(
                        lu, voulu,
                        "{} {format} {rangement:?} coin {rang}",
                        banc.carte.nom
                    );
                }
            }
            println!(
                "{} : {format}, {} rangements",
                banc.carte.nom,
                banc.layouts(format).len()
            );
        }
    }
}

/// What the main plane of this card reads, and the size of its largest mode.
fn plane_layouts(acces: &DrmDeviceFd) -> Vec<Modifier> {
    let principal = |un: &plane::Handle| {
        let proprietes = acces.get_properties(*un).unwrap();
        proprietes.iter().any(|(poignee, valeur)| {
            acces.get_property(*poignee).unwrap().name() == c"type"
                && *valeur == PlaneType::Primary as u64
        })
    };
    let plans = acces.plane_handles().unwrap();
    let plan = plans.into_iter().find(principal).expect("plan principal");
    let proprietes = acces.get_properties(plan).unwrap();
    let liste = proprietes.iter().find_map(|(poignee, valeur)| {
        let info = acces.get_property(*poignee).unwrap();
        (info.name() == c"IN_FORMATS").then(|| acces.get_property_blob(*valeur).unwrap())
    });
    read_layouts(&liste.expect("IN_FORMATS"), ECRAN)
}

/// `drm_format_modifier_blob`: a header, the formats, then each layout with
/// the mask of the 64 formats, from a rank on, that it carries.
fn read_layouts(octets: &[u8], format: Fourcc) -> Vec<Modifier> {
    let u32_a = |ou: usize| u32::from_ne_bytes(octets[ou..ou + 4].try_into().unwrap());
    let u64_a = |ou: usize| u64::from_ne_bytes(octets[ou..ou + 8].try_into().unwrap());
    let (formats, debut) = (u32_a(8), u32_a(12) as usize);
    let (rangements, suite) = (u32_a(16) as usize, u32_a(20) as usize);
    let rang = (0..formats)
        .find(|rang| u32_a(debut + *rang as usize * 4) == format as u32)
        .expect("format de l'écran");
    (0..rangements)
        .map(|un| suite + un * 24)
        .filter(|ou| {
            let premier = u32_a(ou + 8);
            (premier..premier + 64).contains(&rang) && u64_a(*ou) >> (rang - premier) & 1 == 1
        })
        .map(|ou| Modifier::from(u64_a(ou + 16)))
        .collect()
}

/// The kernel makes a screen image of the buffer; nothing is shown, the
/// session in place keeps its screens.
#[test]
fn a_screen_takes_what_wgpu_drew() {
    let mut vus = 0;
    for banc in bancs() {
        let Some(Ok(chemin)) = banc
            .noeud
            .dev_path_with_type(smithay::backend::drm::NodeType::Primary)
            .map(|chemin| std::fs::File::options().read(true).write(true).open(chemin))
        else {
            println!("{} : écran hors d'atteinte", banc.carte.nom);
            continue;
        };
        let acces = DrmDeviceFd::new(DeviceFd::from(OwnedFd::from(chemin)));
        for capacite in [ClientCapability::UniversalPlanes, ClientCapability::Atomic] {
            acces.set_client_capability(capacite, true).unwrap();
        }
        let rangements = plane_layouts(&acces);
        let (_cible, sortie) = banc
            .carte
            .create_shared((3840, 2160), ECRAN, &rangements)
            .unwrap();
        crate::ecran::Partagee::new(&acces, &sortie).unwrap();
        vus += 1;
        println!(
            "{} : {:?} parmi {} rangements de l'écran",
            banc.carte.nom,
            sortie.format().modifier,
            rangements.len()
        );
    }
    assert!(vus > 0, "aucun écran à qui montrer");
}

/// The client is still drawing when it hands its buffer over: blue before,
/// red when it is done.
#[test]
fn the_card_waits_for_the_client_and_the_loop_does_not() {
    for mut banc in bancs() {
        // A busy machine lets the client finish before we even ask: it is
        // then given twice as much to draw.
        let assez = [300, 600, 1200, 2400]
            .into_iter()
            .any(|couches| banc.wait_for_a_slow_client(couches));
        assert!(assez, "{} : client toujours trop rapide", banc.carte.nom);
    }
}

impl Banc {
    /// False when the client was done too early to prove anything.
    fn wait_for_a_slow_client(&mut self, couches: usize) -> bool {
        let cote = 4096;
        let mut partage = self.client_buffer(cote);
        let source = self.carte.import(&partage, false).unwrap();
        let rangements = self.layouts(CLIENT);
        let partagee = self.carte.create_shared((64, 64), CLIENT, &rangements);
        let (cible, sortie) = partagee.unwrap();
        // The pipeline is built before: only the hand-over is measured.
        let dessin = self.show(&source, &cible);

        let bleu = Color32F::new(0.0, 0.0, 1.0, 1.0);
        let attente = self.fill(&mut partage, cote, &[bleu]);
        assert!(attente.is_none_or(|fin| passed(&fin, Duration::from_secs(5))));
        let mut voiles = vec![Color32F::new(0.0, 0.0, 0.1, 0.1); couches];
        voiles.push(Color32F::new(1.0, 0.0, 0.0, 1.0));
        let barriere = self.fill(&mut partage, cote, &voiles);
        let barriere = barriere.expect("GLES donne une barrière");
        let temoin = barriere.try_clone().unwrap();

        let depart = Instant::now();
        let emprunts = vec![
            Emprunt {
                tampon: &source,
                apres: Some(barriere),
            },
            Emprunt {
                tampon: &cible,
                apres: None,
            },
        ];
        let fin = self.carte.submit(emprunts, [dessin]).unwrap();
        let rendu = depart.elapsed();
        // Our fence first: passed while the client still draws, it would
        // mean that the card did not wait.
        let fini = fin.as_ref().is_none_or(|fin| passed(fin, Duration::ZERO));
        if passed(&temoin, Duration::ZERO) {
            return false;
        }
        assert!(!fini, "{} : fini avant le client", self.carte.nom);
        assert!(passed(&fin.unwrap(), Duration::from_secs(10)));
        let total = depart.elapsed();
        assert!(passed(&temoin, Duration::ZERO), "fini sans le client");
        println!(
            "{} : rendu la main en {rendu:?}, image en {total:?}",
            self.carte.nom
        );
        let pixels = self.pixels(&sortie, Rectangle::from_size((64, 64).into()));
        assert_eq!(pixels[..4], [255, 0, 0, 255], "{}", self.carte.nom);
        true
    }

    /// Covers a buffer with these colors, one over the other.
    fn fill(&mut self, tampon: &mut Dmabuf, cote: i32, voiles: &[Color32F]) -> Option<OwnedFd> {
        let entier = Rectangle::from_size((cote, cote).into());
        let mut toile = self.gles.bind(tampon).unwrap();
        let mut trame = self
            .gles
            .render(&mut toile, (cote, cote).into(), Transform::Normal)
            .unwrap();
        for voile in voiles {
            trame.draw_solid(entier, &[entier], *voile).unwrap();
        }
        trame.finish().unwrap().export()
    }
}

/// A client says anything of its buffer; the card only reads what is there.
#[test]
fn a_buffer_that_lies_is_refused() {
    for banc in bancs() {
        let vrai = banc.client_buffer(512);
        let Format { code, modifier } = vrai.format();
        let menti = |taille: (i32, i32), rangement: Modifier, fois: usize| {
            let mut faux = Dmabuf::builder(taille, code, rangement, DmabufFlags::empty());
            let plans = || vrai.handles().zip(vrai.offsets()).zip(vrai.strides());
            for ((fd, debut), pas) in (0..fois).flat_map(|_| plans()) {
                faux.add_plane(fd.try_clone_to_owned().unwrap(), debut, pas);
            }
            banc.carte.import(&faux.build().unwrap(), false).map(drop)
        };
        menti((512, 512), modifier, 1).unwrap();
        for (taille, rangement, fois) in [
            ((512, 8192), modifier, 1),
            ((512, 1 << 24), modifier, 1),
            ((0, 512), modifier, 1),
            ((512, 512), Modifier::Invalid, 1),
            ((512, 512), Modifier::from(0x00ff_ffff_ffff_ff00), 1),
            ((512, 512), modifier, 2),
        ] {
            let erreur = menti(taille, rangement, fois).unwrap_err();
            println!("{} : {erreur:#}", banc.carte.nom);
        }
    }
}

/// An image costs no memory that stays: the same buffers, over and over.
#[test]
fn the_semaphores_are_used_again() {
    for banc in bancs() {
        let rangements = banc.layouts(CLIENT);
        let (cible, _) = banc
            .carte
            .create_shared((64, 64), CLIENT, &rangements)
            .unwrap();
        let mut apres: Option<OwnedFd> = None;
        for image in 0..500 {
            // A card behind its work keeps a semaphore for each image not yet
            // drawn: it is given the time, and only what is never used again
            // counts.
            if image % 100 == 0 {
                let attente = wgpu::PollType::wait_indefinitely();
                banc.carte.appareil.poll(attente).unwrap();
            }
            // Each image waits for the one before.
            let emprunt = Emprunt {
                tampon: &cible,
                apres: apres.take(),
            };
            apres = banc.carte.submit(vec![emprunt], []).unwrap();
        }
        assert!(apres.is_none_or(|fin| passed(&fin, Duration::from_secs(5))));
        banc.carte
            .appareil
            .poll(wgpu::PollType::wait_indefinitely())
            .unwrap();
        let gardes = banc.carte.semaphores();
        println!("{} : {gardes} sémaphores pour 500 images", banc.carte.nom);
        assert!(gardes < 250, "{gardes} sémaphores");
    }
}

#[test]
fn every_format_of_the_desktop_is_read() {
    for banc in bancs() {
        for format in [CLIENT, Fourcc::Argb8888, Fourcc::Xbgr8888, ECRAN] {
            assert!(format_of(format).is_some());
            assert!(!banc.carte.modifiers(format, false).is_empty(), "{format}");
        }
    }
}
