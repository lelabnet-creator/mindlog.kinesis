//! Kinesis dans la machine virtuelle d'essai.

use kinesis_ipc::{Demande, Reponse};
use xtask::bac::racine;
use xtask::vm::Machine;

#[test]
fn kinesis_repond_depuis_la_machine() {
    if !Machine::possible() {
        eprintln!("QEMU ou KVM absent : machine virtuelle non essayée");
        return;
    }
    let depart = std::time::Instant::now();
    let machine = Machine::demarrer(&racine(), &["--sans-fenetre", "800x600"], false).unwrap();
    println!("répond après {:?}", depart.elapsed());
    let Reponse::Etat(etat) = machine.demander(&Demande::Etat).unwrap() else {
        panic!("état attendu");
    };
    assert_eq!(etat.ecran, (0, 0));
    println!("{}", machine.journal());
}
