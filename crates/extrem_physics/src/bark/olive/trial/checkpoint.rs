//! Verified resume for deterministic studies. The scene supplies the expected
//! configuration. Never load arbitrary bytes into a live tree or trust a saved clock.
use super::{Case, Site, Trial};
use crate::bark::Backend;
use crate::impact::Material;

const LAST: u32 = 360;
const TREE_BYTES: usize = 1888;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResumeError {
    Length,
    Version,
    Clock,
    Setup,
    Checksum,
    Diverged,
}

fn checksum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf29ce484222325, |state, b| {
        (state ^ u64::from(*b)).wrapping_mul(0x100000001b3)
    })
}

fn key(site: Site) -> u32 {
    match site {
        Site::Wood(axis, i) => ((axis as u32) << 8) | u32::from(i),
        Site::Solid(id) => 0x10000 | u32::from(id),
    }
}

impl Trial {
    fn header(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(32);
        bytes.extend_from_slice(b"OTR1");
        bytes.extend_from_slice(&self.elapsed.to_le_bytes());
        bytes.push(match self.case {
            Case::Split => 1,
            Case::Local => 2,
            Case::Spread => 3,
            Case::Isolated => 4,
        });
        if let Some(m) = &self.medium {
            bytes.extend_from_slice(&[m.bodies.len() as u8, m.bonds.len() as u8]);
            for body in &m.bodies {
                bytes.extend_from_slice(&body.id.to_le_bytes());
                bytes.push(match body.material {
                    Material::Wood => 0,
                    Material::Steel => 1,
                    Material::Glass => 2,
                    Material::Masonry => 3,
                    Material::Soil => 4,
                });
                bytes.push(body.mass);
                for coordinate in body.position {
                    bytes.extend_from_slice(&coordinate.to_le_bytes());
                }
                bytes.extend_from_slice(&body.initial_temperature.to_le_bytes());
            }
            for b in &m.bonds {
                bytes.extend_from_slice(&key(b.a).to_le_bytes());
                bytes.extend_from_slice(&key(b.b).to_le_bytes());
                bytes.push(b.weight);
            }
        } else {
            bytes.extend_from_slice(&[0, 0]);
        }
        bytes
    }

    /// Canonical receipt for the first 360 material steps, including step zero.
    pub fn checkpoint(&self) -> Result<Vec<u8>, ResumeError> {
        if self.elapsed > LAST {
            return Err(ResumeError::Clock);
        }
        let mut bytes = self.header();
        bytes.extend_from_slice(&self.tree.snapshot());
        if let Some(m) = &self.medium {
            for e in &m.energy[..m.bodies.len()] {
                bytes.extend_from_slice(&e.to_le_bytes());
            }
        }
        bytes.extend_from_slice(&checksum(&bytes).to_le_bytes());
        Ok(bytes)
    }

    /// Match the authored topology and reproduce the prefix on a private candidate.
    /// Full byte comparison catches impossible states even with a recomputed checksum.
    pub fn restore(&mut self, data: &[u8], backend: Backend) -> Result<(), ResumeError> {
        let header = self.header();
        let count = self.medium.as_ref().map_or(0, |m| m.bodies.len());
        let end = header.len() + TREE_BYTES + 4 * count;
        if data.len() != end + 8 {
            return Err(ResumeError::Length);
        }
        if data[..4] != header[..4] {
            return Err(ResumeError::Version);
        }
        let target = u32::from_le_bytes(data[4..8].try_into().unwrap());
        if target > LAST {
            return Err(ResumeError::Clock);
        }
        if data[8..header.len()] != header[8..] {
            return Err(ResumeError::Setup);
        }
        if checksum(&data[..end]).to_le_bytes() != data[end..] {
            return Err(ResumeError::Checksum);
        }
        let mut trial = match &self.medium {
            None => Self::new(self.case),
            Some(m) => {
                Self::coupled(self.case, &m.bodies, &m.bonds).map_err(|_| ResumeError::Setup)?
            }
        };
        for step in 1..=target {
            trial
                .advance_at(step, backend)
                .map_err(|_| ResumeError::Diverged)?;
        }
        if trial.checkpoint()? != data {
            return Err(ResumeError::Diverged);
        }
        *self = trial;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use Backend::{Native, Portable};

    #[test]
    fn resume_reproduces_ignition_quench_and_transfer_on_both_paths() {
        let mut trials: Vec<_> = Case::ALL.map(Trial::new).into();
        trials.push(Trial::bridge(Material::Steel, true).unwrap());
        for mut t in trials {
            let mut resumed = t.clone();
            for step in 0..=360 {
                if step != 0 {
                    t.advance_at(step, Portable).unwrap();
                    resumed.advance_at(step, Native).unwrap();
                }
                if [0, 2, 20, 65, 90, 111, 192, 360].contains(&step) {
                    let bytes = t.checkpoint().unwrap();
                    assert!(resumed.advance(Native));
                    resumed.restore(&bytes, Native).unwrap();
                }
                assert_eq!(resumed, t);
            }
            assert!(t.advance(Portable));
            assert_eq!(t.checkpoint(), Err(ResumeError::Clock));
        }
    }

    #[test]
    fn rejected_resume_is_atomic_even_with_a_resealed_invalid_tree() {
        let mut t = Trial::bridge(Material::Steel, true).unwrap();
        for _ in 0..65 {
            assert!(t.advance(Native));
        }
        let mut data = t.checkpoint().unwrap();
        assert!(t.advance(Native));
        let original = t.clone();
        for length in 0..data.len() {
            assert_eq!(t.restore(&data[..length], Native), Err(ResumeError::Length));
        }
        data.push(0);
        assert_eq!(t.restore(&data, Native), Err(ResumeError::Length));
        data.pop();
        for (i, reason) in [
            (0, ResumeError::Version),
            (7, ResumeError::Clock),
            (8, ResumeError::Setup),
            (120, ResumeError::Checksum),
        ] {
            data[i] ^= 1;
            assert_eq!(t.restore(&data, Native), Err(reason));
            data[i] ^= 1;
        }
        let other = Trial::bridge(Material::Soil, true)
            .unwrap()
            .checkpoint()
            .unwrap();
        assert_eq!(t.restore(&other, Native), Err(ResumeError::Setup));
        data[125] ^= 8;
        let end = data.len() - 8;
        let sum = checksum(&data[..end]);
        data[end..].copy_from_slice(&sum.to_le_bytes());
        assert_eq!(t.restore(&data, Native), Err(ResumeError::Diverged));
        assert_eq!(t, original);
    }
}
