import { execFileSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join, resolve } from 'node:path';

import { AssetHashType, DockerImage } from 'aws-cdk-lib';
import { Platform } from 'aws-cdk-lib/aws-ecr-assets';
import { ContainerImage, CpuArchitecture } from 'aws-cdk-lib/aws-ecs';
import { Architecture, Code } from 'aws-cdk-lib/aws-lambda';
const PACKAGE = join(__dirname, '..');
const PROGRAM = join(PACKAGE, 'assets', 'lambda.zip');
const IMAGE = 'ghcr.io/satellitedish/srv-aws';
/** Where the source of the programs is, in srv's repository. */
const PROGRAMS = join('packages', 'cdk', 'programs');
const DOCKERFILE = join(PROGRAMS, 'Dockerfile');

/** The programs a host runs. */
export interface BoundCode {
  readonly lambda: Code;
  readonly lambdaArchitecture: Architecture;
  readonly image: ContainerImage;
  readonly cpuArchitecture: CpuArchitecture;
}

/** Where the programs a host runs come from. */
export abstract class SrvCode {
  /** Built already, and the same version as this package. Nothing needs to be installed. */
  static published(): SrvCode {
    return new PublishedCode();
  }

  /** Built from a copy of srv's source, with Docker. Slow the first time. */
  static fromSource(directory: string): SrvCode {
    return new SourceCode(directory);
  }

  /**
   * Programs you've built or copied yourself.
   *
   * @param lambdaZip a zip with `srv-aws` in it, named `bootstrap`
   * @param image has `srv-aws`, `srv-convert` and ffmpeg
   */
  static custom(lambdaZip: string, image: ContainerImage, architecture: Architecture = Architecture.X86_64): SrvCode {
    return new CustomCode(lambdaZip, image, architecture);
  }

  /** What's published, or inside srv's own repository, what's there. */
  static default(): SrvCode {
    if (existsSync(PROGRAM)) return SrvCode.published();
    const repository = findRepository(PACKAGE) ?? findRepository(process.cwd());
    return repository ? SrvCode.fromSource(repository) : SrvCode.published();
  }

  /** @internal */
  abstract _bind(): BoundCode;
}

/** srv's own repository, if `from` is somewhere inside of it. */
function findRepository(from: string): string | null {
  for (let folder = resolve(from); ; folder = dirname(folder)) {
    if (existsSync(join(folder, DOCKERFILE))) return folder;
    if (folder === dirname(folder)) return null;
  }
}

const cpu = (architecture: Architecture): CpuArchitecture => (architecture === Architecture.ARM_64 ? CpuArchitecture.ARM64 : CpuArchitecture.X86_64);

class CustomCode extends SrvCode {
  constructor(private readonly zip: string, private readonly image: ContainerImage, private readonly architecture: Architecture) { super(); }

  _bind(): BoundCode {
    return { lambda: Code.fromAsset(this.zip), lambdaArchitecture: this.architecture, image: this.image, cpuArchitecture: cpu(this.architecture) };
  }
}

class PublishedCode extends SrvCode {
  _bind(): BoundCode {
    if (!existsSync(PROGRAM)) {
      throw new Error("This copy of @srv-video/cdk doesn't have srv's programs in it. Use one from a srv release, or build them with code: SrvCode.fromSource('path/to/srv')");
    }
    const { version } = JSON.parse(readFileSync(join(PACKAGE, 'package.json'), 'utf8')) as { version: string };
    return new CustomCode(PROGRAM, ContainerImage.fromRegistry(`${IMAGE}:${version}`), Architecture.X86_64)._bind();
  }
}

class SourceCode extends SrvCode {
  constructor(private readonly directory: string) { super(); }

  _bind(): BoundCode {
    const directory = resolve(this.directory);
    const file = DOCKERFILE;
    if (!existsSync(join(directory, file))) throw new Error(`${directory} isn't a copy of srv's source: there's no ${file}`);
    // For whatever this machine is, as building Rust for another through emulation takes forever.
    const arm = process.arch === 'arm64';
    const [architecture, platform] = arm ? [Architecture.ARM_64, Platform.LINUX_ARM64] : [Architecture.X86_64, Platform.LINUX_AMD64];
    const build = (output: string) => {
      const args = ['build', '--file', join(directory, file), '--platform', platform.platform, '--target', 'lambda', '--output', `type=local,dest=${output}`, directory];
      // What it says goes to the error output, as the CDK uses the other for its own.
      execFileSync(process.env.CDK_DOCKER ?? 'docker', args, { stdio: ['ignore', process.stderr, process.stderr] });
      return true;
    };
    // Known by what comes out, as the CDK would otherwise read all of the source each time, with
    // everything that's been built in it. Skipped when some other stack is the one being deployed.
    const lambda = Code.fromAsset(join(directory, PROGRAMS, 'aws'), {
      assetHashType: AssetHashType.OUTPUT,
      bundling: { image: DockerImage.fromRegistry('alpine'), local: { tryBundle: build } },
    });
    const image = ContainerImage.fromAsset(directory, { file, target: 'host', platform });
    return { lambda, lambdaArchitecture: architecture, image, cpuArchitecture: cpu(architecture) };
  }
}
