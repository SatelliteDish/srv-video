// A srv video host on AWS. Put your account's fingerprint below, then run: npm run deploy
import { App, Stack } from 'aws-cdk-lib';
import { SrvHostServerless } from '@srv-video/cdk';

const app = new App();

const stack = new Stack(app, 'Videos', {
  // To choose where it goes, rather than using your AWS profile's region. A domain needs this too.
  // env: { account: '123456789012', region: 'us-east-1' },
});

// Costs almost nothing while nobody's watching. For one that's always running, change this to SrvHost:
// your videos and everything else stay as they are.
new SrvHostServerless(stack, 'Srv', {
  // Who can create feeds. `srv-host account` shows yours, and so does the account page in the apps.
  admins: ['PUT YOUR FINGERPRINT HERE'],

  // An email when this month's AWS bill gets to 80% of this.
  // budget: { email: 'you@example.com', monthlyUsd: 10 },

  // An address of your own, managed in Route 53. Choose it before anyone follows your feeds.
  // domain: {
  //   name: 'videos.example.com',
  //   hostedZone: HostedZone.fromLookup(stack, 'Zone', { domainName: 'example.com' }), // from 'aws-cdk-lib/aws-route53'
  // },

  // A bucket you already have.
  // bucket: Bucket.fromBucketName(stack, 'Bucket', 'my-videos'), // from 'aws-cdk-lib/aws-s3'

  // Delete every video along with the stack. They're kept otherwise.
  // removalPolicy: RemovalPolicy.DESTROY, // from 'aws-cdk-lib'
});
