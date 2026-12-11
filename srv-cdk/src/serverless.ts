import { Duration, Stack } from 'aws-cdk-lib';
import { HttpApi, HttpStage, type ThrottleSettings } from 'aws-cdk-lib/aws-apigatewayv2';
import { HttpLambdaIntegration } from 'aws-cdk-lib/aws-apigatewayv2-integrations';
import { OriginProtocolPolicy, type IOrigin } from 'aws-cdk-lib/aws-cloudfront';
import { HttpOrigin } from 'aws-cdk-lib/aws-cloudfront-origins';
import { Function as LambdaFunction } from 'aws-cdk-lib/aws-lambda';
import type { Construct } from 'constructs';

import { SrvHostBase, type SrvHostBaseProps } from './base';

export interface SrvHostServerlessProps extends SrvHostBaseProps {
  /**
   * For the function that answers requests. More memory also means more CPU.
   * @default 512
   */
  readonly memorySize?: number;
  /**
   * The most requests to answer, which keeps a flood of them from turning into a large bill. Watching
   * video mostly doesn't count, as that's between viewers and CloudFront.
   * @default - 50 a second, and 100 at once
   */
  readonly throttle?: ThrottleSettings;
}

/**
 * A srv video host that costs almost nothing while nobody's using it.
 *
 * The first visitor in a while waits a moment longer. `SrvHost` doesn't have that, and costs more.
 */
export class SrvHostServerless extends SrvHostBase {
  /** Answers requests. */
  // Only declared, as it's set while the base class is being made, and a field of its own would undo that.
  declare readonly handler: LambdaFunction;

  constructor(scope: Construct, id: string, props: SrvHostServerlessProps) {
    super(scope, id, props);
  }

  /** @internal */
  protected _origin(props: SrvHostServerlessProps): IOrigin {
    const handler = new LambdaFunction(this, 'Api', {
      ...this._functionProps('api'),
      description: 'Answers requests to a srv host',
      ...(props.memorySize === undefined ? {} : { memorySize: props.memorySize }),
      // API Gateway stops waiting at 30.
      timeout: Duration.seconds(29),
    });
    handler.addEnvironment('SRV_ORIGIN_SECRET_PARAM', this._originSecretName);
    this._grantHost('ApiAccess', handler.role!);
    (this as { handler: LambdaFunction }).handler = handler;

    const api = new HttpApi(this, 'Gateway', { createDefaultStage: false, defaultIntegration: new HttpLambdaIntegration('Handler', handler) });
    new HttpStage(this, 'Stage', { httpApi: api, stageName: '$default', autoDeploy: true, throttle: { rateLimit: 50, burstLimit: 100, ...props.throttle } });
    const { region, urlSuffix } = Stack.of(this);
    return new HttpOrigin(`${api.apiId}.execute-api.${region}.${urlSuffix}`, { protocolPolicy: OriginProtocolPolicy.HTTPS_ONLY, customHeaders: this._originHeaders });
  }
}
