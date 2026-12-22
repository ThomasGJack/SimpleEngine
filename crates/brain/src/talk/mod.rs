//! Dialogues IA maison (phase 68) : tokeniseur et petit transformeur écrits de zéro,
//! entraînés et exécutés sur CPU, ancrés sur le monde (ECS).

pub mod data;
pub mod ecs;
pub mod eval;
pub mod file;
pub mod infer;
pub mod iterate;
pub mod model;
pub mod ops;
pub mod recall;
pub mod tokenizer;
pub mod train;
pub mod world;
