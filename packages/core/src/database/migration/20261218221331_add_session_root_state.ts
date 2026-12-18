import type { DatabaseMigration } from "../migration.js"

const migration: DatabaseMigration.Migration = {
  id: "20261218221331_add_session_root_state",
  statements: [
    `
        CREATE TABLE \`session_root_state\` (
          \`session_id\` text NOT NULL,
          \`root_id\` text NOT NULL,
          \`directory\` text NOT NULL,
          \`selected\` integer DEFAULT false NOT NULL,
          \`last_seen\` integer NOT NULL,
          CONSTRAINT \`session_root_state_pk\` PRIMARY KEY(\`session_id\`, \`root_id\`, \`directory\`),
          CONSTRAINT \`fk_session_root_state_session_id_session_v2_id_fk\` FOREIGN KEY (\`session_id\`) REFERENCES \`session_v2\`(\`id\`) ON DELETE CASCADE
        );
      `,
    `ALTER TABLE \`session_v2\` ADD \`root_revision\` integer DEFAULT 0 NOT NULL;`,
  ],
}

export default migration
