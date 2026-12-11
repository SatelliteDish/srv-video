import { Stack } from 'aws-cdk-lib';
import { PolicyStatement, type IGrantable } from 'aws-cdk-lib/aws-iam';
import type { IParameter } from 'aws-cdk-lib/aws-ssm';
import type { Construct } from 'constructs';

/** Where a host keeps everything except video. */
export abstract class SrvDatabase {
  /** An Aurora DSQL cluster you already have, in this account and region. Give the host one of its own. */
  static dsql(clusterIdentifier: string): SrvDatabase {
    return new DsqlDatabase(clusterIdentifier);
  }

  /**
   * Any Postgres that can be reached over the internet, such as Neon or Supabase.
   *
   * @param url an encrypted parameter holding a `postgres://` URL, from
   * `StringParameter.fromSecureStringParameterAttributes`
   */
  static postgres(url: IParameter): SrvDatabase {
    return new PostgresDatabase(url);
  }

  /** @internal */
  abstract _environment(scope: Construct): Record<string, string>;
  /** @internal */
  abstract _grant(scope: Construct, grantee: IGrantable): void;
}

class DsqlDatabase extends SrvDatabase {
  constructor(private readonly identifier: string) { super(); }

  _environment(scope: Construct): Record<string, string> {
    return { SRV_DSQL_ENDPOINT: `${this.identifier}.dsql.${Stack.of(scope).region}.on.aws` };
  }

  _grant(scope: Construct, grantee: IGrantable): void {
    const resource = Stack.of(scope).formatArn({ service: 'dsql', resource: 'cluster', resourceName: this.identifier });
    grantee.grantPrincipal.addToPrincipalPolicy(new PolicyStatement({ actions: ['dsql:DbConnectAdmin'], resources: [resource] }));
  }
}

class PostgresDatabase extends SrvDatabase {
  constructor(private readonly url: IParameter) { super(); }

  _environment(): Record<string, string> {
    return { SRV_DATABASE_URL_PARAM: this.url.parameterName };
  }

  _grant(_scope: Construct, grantee: IGrantable): void {
    this.url.grantRead(grantee);
  }
}
