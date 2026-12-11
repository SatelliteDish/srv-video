// Puts srv-aws in the package, as a zip of just that, for a release:
//
//   node pack-lambda.js path/to/bootstrap
//
// A zip rather than the file, so it's still marked as a program whatever computer it's deployed from.
const { mkdirSync, readFileSync, writeFileSync } = require('node:fs');
const { join } = require('node:path');
const { crc32, deflateRawSync } = require('node:zlib');

const program = readFileSync(process.argv[2]);
const name = Buffer.from('bootstrap');
const packed = deflateRawSync(program, { level: 9 });

/** What a zip says about a file, twice: before it, and in the list at the end. 1980-01-01 is the earliest it can. */
const about = Buffer.alloc(26);
about.writeUInt16LE(20, 0); // needs version 2.0
about.writeUInt16LE(0, 2);
about.writeUInt16LE(8, 4); // deflated
about.writeUInt16LE(0, 6);
about.writeUInt16LE(0x21, 8);
about.writeUInt32LE(crc32(program), 10);
about.writeUInt32LE(packed.length, 14);
about.writeUInt32LE(program.length, 18);
about.writeUInt16LE(name.length, 22);

const local = Buffer.concat([Buffer.from('PK\x03\x04'), about, name, packed]);
const listed = Buffer.alloc(14);
listed.writeUInt32LE((0o100755 << 16) >>> 0, 6); // a file anyone can run
const list = Buffer.concat([Buffer.from('PK\x01\x02'), Buffer.from([20, 3]), about, listed, name]);
const end = Buffer.alloc(18);
end.writeUInt16LE(1, 4);
end.writeUInt16LE(1, 6);
end.writeUInt32LE(list.length, 8);
end.writeUInt32LE(local.length, 12);

mkdirSync(join(__dirname, 'assets'), { recursive: true });
writeFileSync(join(__dirname, 'assets', 'lambda.zip'), Buffer.concat([local, list, Buffer.from('PK\x05\x06'), end]));
console.log(`assets/lambda.zip: ${(packed.length / 1048576).toFixed(1)} MiB`);
